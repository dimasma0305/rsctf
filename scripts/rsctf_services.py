"""Declarative RSCTF service management. No shell or dynamic provider imports."""

import http.client
import ipaddress
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile


MANIFEST = Path('.rsctf/installation.json')
NAME = re.compile(r'[A-Za-z0-9][A-Za-z0-9_.-]{0,127}')
UNIT = re.compile(r'[A-Za-z0-9_][A-Za-z0-9_.@-]{0,239}\.service')
PROJECT = re.compile(r'[a-z0-9][a-z0-9_-]{0,127}')
SOCKET = re.compile(r'unix:///[A-Za-z0-9_./-]+')
PINNED_IMAGE = re.compile(r'[a-z0-9][a-z0-9.-]*(?::[0-9]{1,5})?(?:/[a-z0-9][a-z0-9._-]*)+@sha256:[0-9a-f]{64}')
VERSION = re.compile(r'(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)\.(?:0|[1-9][0-9]*)')
REVISION = re.compile(r'[0-9a-f]{40}')
IMAGE_ID = re.compile(r'sha256:[0-9a-f]{64}')
OPERATIONS = ('status', 'doctor', 'logs', 'restart')


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def matches(pattern, value):
    return isinstance(value, str) and pattern.fullmatch(value) is not None


def execute(argv, hint, *, logs=False, timeout=12, env=None):
    try:
        result = subprocess.run(argv, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE,
                                stderr=subprocess.STDOUT if logs else subprocess.PIPE,
                                timeout=timeout, env=env)
    except FileNotFoundError:
        raise RuntimeError(f'{argv[0]} is missing. {hint}') from None
    except (OSError, subprocess.TimeoutExpired):
        raise RuntimeError(f'{argv[0]} could not finish. {hint}') from None
    # Errors may contain rendered configuration or credentials.
    require(result.returncode == 0, f'{argv[0]} failed. {hint}')
    return result.stdout.decode('utf-8', errors='replace')


SENSITIVE = re.compile(
    r'password|passwd|secret|token|authorization|bearer|cookie|api[_ -]?key|'
    r'credential|private key|(?:postgres(?:ql)?|redis)://|://[^/\s]+@|'
    r'[A-Za-z0-9_+/=-]{48,}', re.IGNORECASE)
ANSI = re.compile(r'\x1b\[[0-9;]*[A-Za-z]')


def safe_logs(content):
    private = False
    for line in content.splitlines():
        line = ''.join(c for c in ANSI.sub('', line) if c.isprintable())
        if '-----BEGIN ' in line:
            private = True
        if private or SENSITIVE.search(line):
            yield '[sensitive log line omitted]'
        else:
            yield line[:2048]
        if '-----END ' in line:
            private = False


class Service:
    fields = set()
    manageable = False

    def __init__(self, config):
        allowed = self.fields | {'provider'}
        if self.manageable:
            allowed.add('restart')
        require(config.keys() <= allowed, 'Unknown service field. Check the manifest schema.')
        self.restartable = config.get('restart', False)
        require(type(self.restartable) is bool, 'restart must be a boolean.')


class Systemd(Service):
    fields = {'scope', 'unit'}
    manageable = True

    def __init__(self, config):
        super().__init__(config)
        scope, unit = config.get('scope'), config.get('unit')
        require(scope in ('system', 'user') and matches(UNIT, unit),
                'Specify a systemd service unit and scope (user or system).')
        self.unit = unit
        self.scope = '--' + scope
        self.hint = f'Check systemctl {self.scope} status {unit} and the service owner.'

    def status(self):
        result = execute(['systemctl', self.scope, 'show', '--property=LoadState,ActiveState,SubState',
                          self.unit], self.hint)
        states = dict(line.split('=', 1) for line in result.splitlines() if '=' in line)
        state = states.get('ActiveState', 'unknown')
        loaded = states.get('LoadState') == 'loaded'
        return loaded and state == 'active', f'{self.unit} {state} ({states.get("SubState", "unknown")})'

    def logs(self, tail):
        return execute(['journalctl', self.scope, '--no-pager', '-o', 'cat', '-n', str(tail),
                        '-u', self.unit], self.hint, logs=True)

    def restart(self):
        execute(['systemctl', self.scope, '--no-ask-password', 'restart', self.unit],
                self.hint, timeout=180)


class Compose(Service):
    """Resolve existing replicas by Compose labels, without evaluating a Compose file."""

    fields = {'project', 'service', 'dockerHost'}
    manageable = True

    def __init__(self, config):
        super().__init__(config)
        self.project, self.service = config.get('project'), config.get('service')
        require(matches(PROJECT, self.project) and matches(NAME, self.service),
                'Specify a valid Compose project and service.')
        self.host = config.get('dockerHost')
        self.env = os.environ.copy()
        self.hint = f'Check the Docker socket and Compose service {self.project}/{self.service}.'
        if 'dockerHost' in config:
            require(matches(SOCKET, self.host) and '..' not in self.host.split('/'),
                    'dockerHost must be a local unix:/// socket path.')
            for key in ('DOCKER_CONTEXT', 'DOCKER_TLS_VERIFY', 'DOCKER_CERT_PATH'):
                self.env.pop(key, None)
            self.env['DOCKER_HOST'] = self.host

    def docker(self, *args, **kwargs):
        return execute(['docker', *args], self.hint, env=self.env, **kwargs)

    def replicas(self):
        ids = self.docker('ps', '--all', '--quiet', '--no-trunc',
                          '--filter', f'label=com.docker.compose.project={self.project}',
                          '--filter', f'label=com.docker.compose.service={self.service}',
                          '--filter', 'label=com.docker.compose.oneoff=False').split()
        require(ids and all(re.fullmatch('[0-9a-f]{64}', item) for item in ids),
                f'No matching containers. {self.hint}')
        return ids

    def status(self):
        ids = self.replicas()
        template = '{{.State.Status}} {{if .State.Health}}{{.State.Health.Status}}{{end}}'
        rows = self.docker('inspect', '--type', 'container', '--format', template, *ids).splitlines()
        states = [row.strip() for row in rows]
        healthy = len(states) == len(ids) and all(s in ('running', 'running healthy') for s in states)
        return healthy, f'{self.project}/{self.service} ' + ', '.join(states)

    def logs(self, tail):
        return '\n'.join(self.docker('logs', '--tail', str(tail), item, logs=True)
                         for item in self.replicas())

    def restart(self):
        self.docker('restart', *self.replicas(), timeout=360)


class LocalEndpoint(Service):
    fields = {'host', 'port'}

    def __init__(self, config):
        super().__init__(config)
        self.host, self.port = config.get('host'), config.get('port')
        require(isinstance(self.host, str) and type(self.port) is int and 1 <= self.port <= 65535,
                'Specify a literal IP and a port between 1 and 65535.')
        ip = ipaddress.ip_address(self.host)
        require(not ip.is_unspecified and not ip.is_multicast, 'Specify a concrete endpoint.')
        self.address = f'[{ip}]:{self.port}' if ip.version == 6 else f'{ip}:{self.port}'
        self.hint = f'Check the service binding at {self.address}.'


class Health(LocalEndpoint):
    def status(self):
        connection = http.client.HTTPConnection(self.host, self.port, timeout=3)
        try:
            connection.request('GET', '/healthz')
            response = connection.getresponse()
            ok = response.status == 200 and response.read(3) == b'ok'
            return ok, f'{self.address}/healthz ' + ('ok' if ok else 'expected HTTP 200 and exact body ok')
        except (OSError, http.client.HTTPException):
            return False, f'{self.address}/healthz unreachable'
        finally:
            connection.close()


class Listener(LocalEndpoint):
    def status(self):
        # A local socket check avoids sending non-TLS probes to a mutual TLS listener.
        rows = execute(['ss', '-H', '-ltn'], 'Install iproute2 to inspect local TCP listeners.')
        active = any(len(fields) >= 4 and fields[3] == self.address
                     for fields in (line.split() for line in rows.splitlines()))
        return active, f'{self.address} ' + ('listening' if active else 'not listening')


class Release:
    """Read-only checks for a named set of Compose services on one release."""

    # Request only the fields used below. Do not collect container environments,
    # all image labels, registry credentials or health-check output.
    image_fields = ('[{{json .Id}},{{json (index .Config.Labels "org.opencontainers.image.version")}},'
                    '{{json (index .Config.Labels "org.opencontainers.image.revision")}}]')
    replica_fields = ('[{{json .Id}},{{json .Image}},{{json .Config.Image}},{{json .State.Status}},'
                      '{{if .State.Health}}{{json .State.Health.Status}}{{else}}null{{end}}]')

    def __init__(self, config, services):
        require(isinstance(config, dict) and config.keys() == {'image', 'version', 'revision', 'replicas'},
                'Release verification requires image, version, revision and replicas.')
        self.image = config['image']
        self.version = config['version']
        self.revision = config['revision']
        self.replicas = config['replicas']
        require(matches(PINNED_IMAGE, self.image) and len(self.image) <= 512,
                'Pin the release image by repository and full sha256 digest.')
        require(matches(VERSION, self.version) and len(self.version) <= 64
                and matches(REVISION, self.revision),
                'Specify a stable X.Y.Z version and its full lowercase Git commit.')
        require(isinstance(self.replicas, dict) and self.replicas and all(
            isinstance(services.get(name), Compose) and type(count) is int and 1 <= count <= 256
            for name, count in self.replicas.items()
        ), 'Release replicas must map configured Compose services to counts from 1 to 256.')

    @staticmethod
    def row(raw, size):
        try:
            fields = json.loads(raw)
        except (ValueError, RecursionError):
            fields = None
        require(isinstance(fields, list) and len(fields) == size and all(
            isinstance(value, str) for value in fields
        ), 'Incomplete Docker release metadata. Check image labels and container health checks.')
        return fields

    def inspect(self, name, service):
        ids = service.replicas()
        expected = self.replicas[name]
        require(len(ids) == len(set(ids)) == expected,
                f'Expected {expected} distinct replicas, found {len(set(ids))}.')
        # Resolve the multi-platform reference on this daemon. The index
        # digest and the local platform image ID are different identities.
        image_id, version, revision = self.row(
            service.docker('image', 'inspect', '--format', self.image_fields, self.image), 3)
        require(matches(IMAGE_ID, image_id) and (version, revision) == (self.version, self.revision),
                'The pinned image does not match the expected release version and commit.')
        rows = service.docker('inspect', '--type', 'container', '--format',
                              self.replica_fields, *ids).splitlines()
        remaining = set(ids)
        for row in rows:
            replica, actual_id, reference, state, health = self.row(row, 5)
            require(replica in remaining, 'Unexpected or duplicate container in release inspection.')
            remaining.remove(replica)
            require((actual_id, reference) == (image_id, self.image),
                    f'Replica {replica[:12]} is running a different image or reference.')
            require((state, health) == ('running', 'healthy'),
                    f'Replica {replica[:12]} is not running and healthy.')
        require(not remaining, 'Missing replicas during release inspection.')
        return frozenset(ids)


PROVIDERS = {'systemd': Systemd, 'compose': Compose, 'health': Health, 'listener': Listener}


class Profile:
    def __init__(self, data):
        require(isinstance(data, dict) and data.keys() <= {
            'schemaVersion', 'name', 'services', 'defaultService', 'generatedBy', 'release'
        }, 'Expected an installation object with known fields.')
        require(type(data.get('schemaVersion')) is int and data['schemaVersion'] == 1,
                'Unsupported installation schemaVersion. Expected 1.')
        self.name = data.get('name')
        require(matches(NAME, self.name), 'Invalid installation name.')
        self.generator = data.get('generatedBy')
        require(self.generator in (None, 'installer', 'development'), 'Unknown manifest generator.')
        items = data.get('services')
        require(isinstance(items, dict) and 1 <= len(items) <= 128, 'Expected 1 to 128 services.')
        self.services = {}
        for name, config in items.items():
            require(matches(NAME, name) and isinstance(config, dict), 'Invalid service entry.')
            kind = config.get('provider')
            require(isinstance(kind, str) and kind in PROVIDERS,
                    f'{name}: choose a provider from {", ".join(PROVIDERS)}.')
            self.services[name] = PROVIDERS[kind](config)
        self.release = Release(data['release'], self.services) if 'release' in data else None
        self.default = data.get('defaultService')
        if self.default is not None:
            require(matches(NAME, self.default) and self.default in self.services,
                    'defaultService must identify a configured service.')

    def run(self, command, target=None, tail=100):
        if command in ('status', 'doctor'):
            print(f'RSCTF installation: {self.name}')
            healthy = True
            checked = {}
            seen = set()
            for name, service in self.services.items():
                try:
                    if self.release and name in self.release.replicas:
                        ids = self.release.inspect(name, service)
                        require(seen.isdisjoint(ids), 'A replica was already counted for another service.')
                        seen.update(ids)
                        checked[name] = ids
                        ok, detail = True, 'healthy replicas ' + ', '.join(sorted(i[:12] for i in ids))
                    else:
                        ok, detail = service.status()
                    if not ok and command == 'doctor':
                        detail += '. ' + service.hint
                except RuntimeError as error:
                    ok, detail = False, str(error)
                print(f'{"OK" if ok else "FAIL":4}  {name:18} {detail}')
                healthy &= ok
            require(healthy, 'One or more services need attention. Check the failed services and their logs.')
            if self.release:
                for name, ids in checked.items():
                    current = self.services[name].replicas()
                    require(len(current) == len(ids) and set(current) == ids,
                            f'{name} changed during release verification. Retry after rollout settles.')
                digest = self.release.image.rsplit('@', 1)[1]
                print(f'Verified {len(seen)} replicas on v{self.release.version} '
                      f'({self.release.revision}, {digest})')
            return

        name = target or self.default
        if name not in self.services:
            eligible = [key for key, service in self.services.items()
                        if (service.restartable if command == 'restart' else service.manageable)]
            require(eligible, f'No service supports {command}. Check the configured service manager.')
            raise RuntimeError(f'Choose a service for {command}: ' + ', '.join(eligible))
        service = self.services[name]
        if command == 'logs':
            require(service.manageable, f'{name} has no logs. Select a systemd or Compose service.')
            for line in safe_logs(service.logs(tail)):
                print(line)
        elif command == 'restart':
            require(service.restartable, f'Restart is disabled for {name}. Check its service manager.')
            service.restart()
            print(f'Restarted {name}. Check ./rsctf status for readiness.')
        else:
            raise RuntimeError('This profile does not support that operation.')


def unique_keys(items):
    result = dict(items)
    require(len(items) == len(result), 'Duplicate field in installation manifest.')
    return result


def load(path):
    require(path.is_file() and path.stat().st_size <= 65536,
            f'Expected an installation manifest of at most 64 KiB at {path}.')
    try:
        return Profile(json.loads(path.read_text(encoding='utf-8'), object_pairs_hook=unique_keys))
    except (ValueError, RecursionError):
        raise RuntimeError(f'Invalid JSON or endpoint in {path}.') from None


def discover(root, explicit):
    path = root / MANIFEST if explicit is None else explicit
    if explicit is not None or path.exists() or path.is_symlink():
        return load(path)
    return None


def guided(project, names, host=None):
    services = {}
    for name in names:
        config = dict(provider='compose', project=project, service=name, restart=name == 'rsctf')
        if host:
            config['dockerHost'] = host
        services[name] = config
    return dict(schemaVersion=1, name='guided', generatedBy='installer',
                defaultService='rsctf', services=services)


def record(root, data):
    profile = Profile(data)
    path = root / MANIFEST
    require(not path.parent.is_symlink() and not path.is_symlink(),
            'Refusing to write a manifest through a symlink.')
    if profile.generator == 'development' and (root / 'deploy/.env').exists() and not path.exists():
        print('Keeping guided installation discovery. Use a separate checkout for development.')
        return
    path.parent.mkdir(mode=0o700, exist_ok=True)
    if path.exists() and load(path).generator != profile.generator:
        print('Keeping the existing installation manifest. Use --config for a separate profile.')
        return
    handle = tempfile.NamedTemporaryFile(mode='w', dir=path.parent, delete=False)
    temporary = Path(handle.name)
    try:
        with handle:
            json.dump(data, handle, indent=2)
            handle.write('\n')
        require(temporary.stat().st_size <= 65536, 'Generated service manifest exceeds 64 KiB.')
        os.replace(temporary, path)
    finally:
        temporary.unlink(missing_ok=True)


if __name__ == '__main__':
    try:
        if len(sys.argv) == 2:
            document = guided(sys.argv[1], sys.stdin.read().split(), os.environ.get('DOCKER_HOST'))
        else:
            document = json.load(sys.stdin, object_pairs_hook=unique_keys)
        record(Path(__file__).resolve().parent.parent, document)
    except (RuntimeError, ValueError, OSError) as error:
        sys.exit(f'RSCTF: {error}')
