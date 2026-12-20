#!/usr/bin/env python3
"""Maintenance recovery boundaries; optional real Docker/PostgreSQL restore drill."""
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch

spec = importlib.util.spec_from_file_location('manage', Path(__file__).with_name('manage.py'))
manage = importlib.util.module_from_spec(spec)
spec.loader.exec_module(manage)
IMAGE = 'ghcr.io/dimasma0305/rsctf@sha256:3eb2a3591ac3acc41664d2120f8a26dbf9dc519b0fc888c1ec31a821e121db7b'


def archive(path, name='upload.txt', data=b'uploaded evidence'):
    with tarfile.open(path, 'w') as handle:
        member = tarfile.TarInfo(name)
        member.size = len(data)
        member.uid, member.gid, member.mode = 1234, 2345, 0o640
        handle.addfile(member, io.BytesIO(data))


class Fixture:
    def __init__(self, root):
        self.root = root
        self.deploy = root / 'deploy'
        self.deploy.mkdir()
        self.env_path = self.deploy / '.env'
        self.env_path.write_text('RSCTF_IMAGE=' + IMAGE + '\n')
        (self.deploy / 'release.env').write_text('RSCTF_RELEASE_VERSION=v0.1.156\n')
        self.image = IMAGE
        self.running = True
        self.events = []
        self.copy_failure = False

    def runtime(self):
        return {'State': {'Running': self.running}}

    def call(self, *args, **kwargs):
        self.events.append(args[0])
        if args[0] == 'stop': self.running = False
        if args[0] == 'start': self.running = True
        if args[0] == 'exec':
            assert not self.running, 'database snapshot must have no application writer'
            kwargs['stdout'].write(b'PGDMP-test-fixture')

    def copy_files(self, destination):
        assert not self.running, 'file snapshot must have no application writer'
        if self.copy_failure: raise RuntimeError('injected copy failure')
        archive(destination)


class ServiceManagement(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='rsctf-services-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.path = self.root / manage.services.MANIFEST
        self.profile = dict(schemaVersion=1, name='preview', defaultService='site', services={
            'site': dict(provider='systemd', unit='example@alpha.service', scope='user', restart=True),
            'cache': dict(provider='compose', project='fixture', service='cache',
                          dockerHost='unix:///run/user/123/docker.sock'),
        })

    def invoke(self, *args):
        capture = io.StringIO()
        with patch.object(manage, 'ROOT', self.root), patch.object(manage.sys, 'argv', ['rsctf', *args]), \
                patch('sys.stdout', capture):
            manage.main()
        return capture.getvalue()

    def test_discovery_prefers_explicit_file_and_never_falls_through_invalid_input(self):
        m = manage.services
        self.assertIsNone(m.discover(self.root, None))
        m.record(self.root, self.profile)
        self.assertEqual(m.discover(self.root, None).name, 'preview')
        self.assertEqual(self.path.stat().st_mode & 0o777, 0o600)
        custom = self.root / 'other.json'
        custom.write_text(json.dumps({**self.profile, 'name': 'other'}))
        with patch.object(m.Systemd, 'status', return_value=(True, 'ok')), \
                patch.object(m.Compose, 'status', return_value=(True, 'ok')), \
                patch.object(manage, 'Installation', side_effect=AssertionError):
            self.assertIn('other', self.invoke('--config', str(custom), 'status'))
            self.assertIn('other', self.invoke('status', '--config', str(custom)))
            self.assertIn('preview', self.invoke('doctor'))
            custom.unlink()
            with self.assertRaisesRegex(RuntimeError, 'manifest'):
                self.invoke('--config', str(custom), 'status')
            self.path.write_text('{"schemaVersion":1,"schemaVersion":2}')
            with self.assertRaisesRegex(RuntimeError, 'Duplicate'):
                self.invoke('status')

    def test_manual_profile_is_preserved_and_symlinks_are_not_written(self):
        m = manage.services
        m.record(self.root, self.profile)
        before = self.path.read_bytes()
        m.record(self.root, m.guided('other', ['rsctf']))
        self.assertEqual(self.path.read_bytes(), before)
        self.path.unlink()
        self.path.symlink_to(self.root / 'unrelated')
        with self.assertRaisesRegex(RuntimeError, 'symlink'):
            m.record(self.root, self.profile)
        self.assertFalse((self.root / 'unrelated').exists())

    def test_development_setup_cannot_shadow_legacy_guided_install(self):
        Fixture(self.root)
        manage.services.record(self.root, {**self.profile, 'generatedBy': 'development'})
        self.assertFalse(self.path.exists())

    def test_rejects_untrusted_fields_targets_and_arguments_before_dispatch(self):
        m = manage.services
        for data in [dict(schemaVersion=True), dict(schemaVersion=2), dict(password='sensitive'),
                     dict(defaultService='missing'), dict(services={})]:
            with self.assertRaises(RuntimeError):
                m.Profile({**self.profile, **data})
        for changes in [
            dict(command='arbitrary'), dict(unit='--help'), dict(unit='bad;echo.service'),
            dict(provider='shell'), dict(scope='invalid'), dict(restart='yes'),
        ]:
            with self.assertRaises(RuntimeError):
                m.Profile({**self.profile, 'services': {'site': {**self.profile['services']['site'], **changes}}})
        for changes in [dict(dockerHost='tcp://other:2375'), dict(dockerHost='unix:///tmp/../x'),
                        dict(project='--bad'), dict(service='*')]:
            with self.assertRaises(RuntimeError):
                m.Compose({**self.profile['services']['cache'], **changes})
        for port in [0, 65536, '80', True]:
            with self.assertRaises(RuntimeError):
                m.Health(dict(provider='health', host='127.0.0.1', port=port))

    def test_systemd_scope_and_restart_guards(self):
        m = manage.services
        m.record(self.root, self.profile)
        with patch.object(m, 'execute', return_value='') as execute:
            self.invoke('restart')
            self.assertEqual(execute.call_args.args[0],
                             ['systemctl', '--user', '--no-ask-password', 'restart', 'example@alpha.service'])
            self.profile['services']['site']['scope'] = 'system'
            m.record(self.root, self.profile)
            self.invoke('logs', 'site', '--tail', '5')
            self.assertEqual(execute.call_args.args[0],
                             ['journalctl', '--system', '--no-pager', '-o', 'cat', '-n', '5', '-u', 'example@alpha.service'])
            execute.reset_mock()
            with self.assertRaisesRegex(RuntimeError, 'disabled'):
                self.invoke('restart', 'cache')
            with self.assertRaisesRegex(RuntimeError, 'log tail'):
                self.invoke('logs', '--tail', '9999')
            (self.root / '.rsctf-update.json').write_text('{}')
            with self.assertRaisesRegex(RuntimeError, 'pending update'):
                self.invoke('restart')
            execute.assert_not_called()

    def test_compose_pins_socket_and_checks_all_replicas(self):
        m = manage.services
        with patch.dict(os.environ, DOCKER_CONTEXT='unrelated', DOCKER_HOST='unix:///wrong'):
            service = m.Compose({**self.profile['services']['cache'], 'restart': True})
        self.assertNotIn('DOCKER_CONTEXT', service.env)
        self.assertEqual(service.env['DOCKER_HOST'], 'unix:///run/user/123/docker.sock')
        ids = ['a' * 64, 'b' * 64]
        with patch.object(m, 'execute', side_effect=['\n'.join(ids), 'running healthy\nrunning unhealthy\n',
                                                    '\n'.join(ids), '']) as execute:
            self.assertFalse(service.status()[0])
            self.assertIn('label=com.docker.compose.service=cache', execute.call_args_list[0].args[0])
            self.assertIn('label=com.docker.compose.project=fixture', execute.call_args_list[0].args[0])
            self.assertIn('label=com.docker.compose.oneoff=False', execute.call_args_list[0].args[0])
            service.restart()
            self.assertEqual(execute.call_args.args[0], ['docker', 'restart', *ids])
        with patch.object(m, 'execute', return_value=''):
            with self.assertRaisesRegex(RuntimeError, 'No matching containers'):
                service.restart()

    def test_diagnostics_continue_after_failure_and_logs_do_not_print_secrets(self):
        m = manage.services
        m.record(self.root, self.profile)
        with patch.object(m.Systemd, 'status', return_value=(False, 'inactive')), \
                patch.object(m.Compose, 'status', side_effect=RuntimeError('Docker unavailable')), \
                patch('sys.stdout', new_callable=io.StringIO) as stdout:
            with self.assertRaisesRegex(RuntimeError, 'attention'):
                m.load(self.path).run('doctor')
            self.assertIn('systemctl --user status', stdout.getvalue())
            self.assertIn('Docker unavailable', stdout.getvalue())
        logs = ('ready\nSetup token: one\nAuthorization: Bearer two\nredis://user:three@db\n'
                '-----BEGIN PRIVATE KEY-----\nfour\n-----END PRIVATE KEY-----\n\x1b[31mhealthy\x1b[0m')
        with patch.object(m.Systemd, 'logs', return_value=logs):
            result = self.invoke('logs')
        self.assertNotRegex(result, 'one|two|three|four|\\x1b')
        self.assertIn('healthy', result)
        self.assertIn('ready', result)
        with patch.object(subprocess, 'run', return_value=subprocess.CompletedProcess([], 1, b'sensitive', b'sensitive')):
            with self.assertRaises(RuntimeError) as failure:
                self.invoke('logs')
            self.assertNotIn('sensitive', str(failure.exception))

    def test_health_checks_are_exact_and_listeners_are_passive(self):
        m = manage.services
        health = m.Health(dict(provider='health', host='127.0.0.1', port=12345))
        with patch.object(m.http.client, 'HTTPConnection') as http:
            response = http.return_value.getresponse.return_value
            for status, body, expected in [(200, b'ok', True), (200, b'ok\n', False), (302, b'ok', False)]:
                response.status = status
                response.read.return_value = body
                self.assertEqual(health.status()[0], expected)
                http.return_value.request.assert_called_with('GET', '/healthz')
        listener = m.Listener(dict(provider='listener', host='10.12.0.5', port=12121))
        with patch.object(m, 'execute', return_value='LISTEN 0 1 10.12.0.5:12121 0.0.0.0:*') as execute:
            self.assertTrue(listener.status()[0])
            execute.return_value = 'LISTEN 0 1 10.12.0.5:12122 0.0.0.0:*'
            self.assertFalse(listener.status()[0])

    def test_service_profiles_cannot_select_a_release_maintenance_target(self):
        m = manage.services
        m.record(self.root, self.profile)
        with patch.object(manage, 'Installation', side_effect=AssertionError), \
                patch.object(manage, 'restore', side_effect=AssertionError):
            for args in [('backup',), ('update',), ('backups', 'enable'), ('restore', 'a', '--to', 'b')]:
                with self.assertRaisesRegex(RuntimeError, 'guided installation'):
                    self.invoke(*args)
            with self.assertRaisesRegex(RuntimeError, 'guided installation'):
                self.invoke('--config', str(self.path), 'backup')

    def test_legacy_discovery_uses_verified_installation_and_preserves_backup(self):
        installation = Fixture(self.root)
        installation.project = 'legacy'
        installation.config = {'services': {'rsctf': {}, 'db': {}}}
        installation.environment = {}
        with patch.object(manage, 'Installation', return_value=installation), \
                patch.object(manage.services.Compose, 'status', return_value=(True, 'ok')) as status, \
                patch.object(manage, 'backup') as backup:
            self.assertIn('guided', self.invoke('status'))
            self.assertEqual(status.call_count, 2)
            self.invoke('backup')
            manage.services.record(self.root, manage.services.guided('legacy', ['rsctf']))
            self.invoke('backup')
            self.assertEqual(backup.call_count, 2)
            manage.services.record(self.root, manage.services.guided('other', ['rsctf']))
            with self.assertRaisesRegex(RuntimeError, 'disagree'):
                self.invoke('backup')
            self.assertEqual(backup.call_count, 2)

    def test_guided_restart_requires_the_matching_validated_runtime(self):
        installation = Fixture(self.root)
        installation.project = 'fixture'
        installation.environment = {}
        manage.services.record(self.root, manage.services.guided('fixture', ['rsctf', 'db']))
        with patch.object(manage, 'Installation', return_value=installation), \
                patch.object(installation, 'runtime', side_effect=RuntimeError('image mismatch')), \
                patch.object(manage.services.Compose, 'restart') as restart:
            with self.assertRaisesRegex(RuntimeError, 'image mismatch'):
                self.invoke('restart')
            with self.assertRaisesRegex(RuntimeError, 'application service'):
                self.invoke('restart', 'db')
            restart.assert_not_called()

    def test_guided_restart_and_doctor_check_the_configured_socket(self):
        installation = Fixture(self.root)
        installation.project = 'fixture'
        installation.environment = {}
        socket = 'unix:///run/user/456/compose.sock'
        manage.services.record(self.root, manage.services.guided('fixture', ['rsctf'], socket))
        with patch.object(manage, 'Installation', return_value=installation), \
                patch.object(installation, 'runtime') as runtime, patch.object(manage, 'run') as host, \
                patch.object(manage.services.Compose, 'status', return_value=(True, 'ok')), \
                patch.object(manage.services.Compose, 'restart') as restart:
            self.invoke('doctor')
            self.assertEqual(host.call_args.kwargs['env']['DOCKER_HOST'], socket)
            self.invoke('restart')
            self.assertEqual(runtime.call_args.kwargs['docker_env']['DOCKER_HOST'], socket)
            restart.assert_called_once()


class ReleaseInventory(unittest.TestCase):
    def setUp(self):
        self.services = {name: dict(provider='compose', project='fixture', service=name)
                         for name in ('web', 'control')}
        self.release = dict(image=IMAGE, version='1.2.3', revision='f' * 40, replicas={'web': 2, 'control': 1})
        self.config = dict(schemaVersion=1, name='rehearsal', services=self.services, release=self.release)
        self.ids = ['a' * 64, 'b' * 64, 'c' * 64]
        self.local = 'sha256:' + 'd' * 64
        self.labels = json.dumps([self.local, '1.2.3', 'f' * 40])
        self.rows = [[item, self.local, IMAGE, 'running', 'healthy'] for item in self.ids]

    def replies(self):
        web = '\n'.join(self.ids[:2])
        control = self.ids[2]
        # Docker can change order without changing membership.
        return [web, self.labels, '\n'.join(map(json.dumps, self.rows[:2])),
                control, self.labels, json.dumps(self.rows[2]),
                '\n'.join(reversed(self.ids[:2])), control]

    def test_reports_expected_index_after_each_replica_and_role_match(self):
        m = manage.services
        for command in ('status', 'doctor'):
            with self.subTest(command=command), patch.object(m, 'execute', side_effect=self.replies()) as execute, \
                    patch('sys.stdout', new_callable=io.StringIO) as stdout:
                m.Profile(self.config).run(command)
                output = stdout.getvalue()
                self.assertIn('Verified 3 replicas on v1.2.3', output)
                self.assertIn(IMAGE.split('@')[1], output)
                for replica in self.ids:
                    self.assertIn(replica[:12], output)
                for call in execute.call_args_list:
                    argv = call.args[0]
                    self.assertIn(argv[1], ['ps', 'inspect', 'image'])
                    self.assertNotIn('.Env', ' '.join(argv))
                    if argv[1] == 'image':
                        self.assertEqual((argv[2], argv[-1]), ('inspect', IMAGE))

    def test_bad_release_metadata_never_reaches_docker(self):
        m = manage.services
        with patch.object(m, 'execute') as execute:
            for change in [dict(image='app:latest'), dict(image='https://user:fixture@invalid/rsctf'),
                           dict(image='--help'), dict(version='latest'), dict(revision='short'),
                           dict(replicas={}), dict(replicas={'missing': 1}), dict(replicas={'web': True}),
                           dict(replicas={'web': 0}), dict(replicas={'web': 257}), dict(extra=True)]:
                with self.subTest(change=change), self.assertRaises(RuntimeError):
                    m.Profile({**self.config, 'release': {**self.release, **change}})
            with self.assertRaises(RuntimeError):
                m.Profile({**self.config, 'services': {**self.services, 'web': dict(
                    provider='health', host='127.0.0.1', port=12345)}})
            execute.assert_not_called()

    def test_missing_mixed_or_replaced_replicas_cannot_pass(self):
        changed = self.ids[0] + '\n' + 'e' * 64
        bad_rows = [
            (0, self.ids[0]), (1, 'sha256:' + 'e' * 64), (2, IMAGE.replace('3eb2', 'feed')),
            (2, 'sensitive-fixture'), (3, 'exited'), (4, 'unhealthy'), (4, None),
        ]
        cases = [(2, 'sensitive-fixture'), (2, json.dumps(self.rows[0])),
                 (4, self.labels.replace('1.2.3', '1.2.2')),
                 (4, self.labels.replace('f' * 40, 'e' * 40)), (6, changed)]
        for column, value in bad_rows:
            row = self.rows[1].copy()
            row[column] = value
            cases.append((2, '\n'.join(map(json.dumps, [self.rows[0], row]))))
        for index, bad in cases:
            replies = self.replies()
            replies[index] = bad
            with self.subTest(index=index, bad=bad), patch.object(manage.services, 'execute', side_effect=replies), \
                    patch('sys.stdout', new_callable=io.StringIO) as stdout:
                with self.assertRaises(RuntimeError) as failure:
                    manage.services.Profile(self.config).run('doctor')
                self.assertNotIn('Verified ', stdout.getvalue())
                self.assertNotIn('sensitive-fixture', stdout.getvalue() + str(failure.exception))

    def test_under_capacity_and_duplicate_service_aliases_fail(self):
        m = manage.services
        for ids in [self.ids[0], '\n'.join([self.ids[0]] * 2)]:
            with patch.object(m, 'execute', return_value=ids) as execute:
                profile = m.Profile(self.config)
                with self.assertRaisesRegex(RuntimeError, 'distinct replicas'):
                    profile.release.inspect('web', profile.services['web'])
                execute.assert_called_once()
        replies = self.replies()
        replies[3], replies[5] = self.ids[0], json.dumps(self.rows[0])
        with patch.object(m, 'execute', side_effect=replies), patch('sys.stdout', new_callable=io.StringIO) as stdout:
            with self.assertRaises(RuntimeError):
                m.Profile(self.config).run('doctor')
            self.assertIn('already counted', stdout.getvalue())


class Maintenance(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix='rsctf-manage-test-')
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.installation = Fixture(self.root)

    def test_backup_stops_both_writers_and_resumes_after_complete_snapshot(self):
        saved = manage.backup(self.installation)
        self.assertEqual(self.installation.events, ['stop', 'exec', 'start'])
        self.assertTrue(self.installation.running)
        self.assertEqual(manage.verify_backup(saved)['image'], IMAGE)
        self.assertEqual(saved.stat().st_mode & 0o777, 0o700)
        self.assertEqual((saved / 'settings.env').stat().st_mode & 0o777, 0o600)
        (saved / 'database.dump').write_bytes(b'corrupt')
        with self.assertRaisesRegex(RuntimeError, 'verification failed'):
            manage.verify_backup(saved)

    def test_failed_backup_resumes_original_and_does_not_publish_manifest(self):
        self.installation.copy_failure = True
        with self.assertRaisesRegex(RuntimeError, 'injected'):
            manage.backup(self.installation, resume=False)
        self.assertTrue(self.installation.running)
        self.assertEqual(list((self.root / 'backups').glob('*/manifest.json')), [])

    def test_pending_migration_prevents_backup_and_old_image_restart(self):
        (self.root / '.rsctf-update.json').write_text('{}')
        self.installation.running = False
        with self.assertRaisesRegex(RuntimeError, 'interrupted update'):
            manage.backup(self.installation)
        self.assertEqual(self.installation.events, [])

    def test_archive_escape_rejected_before_restore(self):
        for name in ('../escape', '/etc/passwd', 'safe/../../escape'):
            path = self.root / 'bad.tar'
            archive(path, name)
            with self.assertRaisesRegex(RuntimeError, 'unsafe'):
                manage.validate_files_archive(path)
        path = self.root / 'link.tar'
        with tarfile.open(path, 'w') as handle:
            member = tarfile.TarInfo('link')
            member.type = tarfile.SYMTYPE
            member.linkname = '/etc'
            handle.addfile(member)
        with self.assertRaisesRegex(RuntimeError, 'unsafe link'):
            manage.validate_files_archive(path)

    def test_restore_refuses_existing_destination_before_download(self):
        saved = manage.backup(self.installation)
        with patch.object(manage, 'download') as download:
            with self.assertRaisesRegex(RuntimeError, 'new folder'):
                manage.restore(saved, self.root, 8081)
            download.assert_not_called()

    def test_update_state_is_atomically_replaceable_and_private(self):
        path = self.root / 'state.json'
        manage.private_json(path, {'phase': 'backup'})
        manage.private_json(path, {'phase': 'cutover'})
        self.assertEqual(json.loads(path.read_text()), {'phase': 'cutover'})
        self.assertEqual(path.stat().st_mode & 0o777, 0o600)

    def test_duplicate_settings_are_rejected(self):
        path = self.root / 'duplicate.env'
        path.write_text('RSCTF_IMAGE=one\nRSCTF_IMAGE=two\n')
        with self.assertRaisesRegex(RuntimeError, 'duplicate'):
            manage.read_env(path)

    def test_cutover_failure_retry_never_restarts_old_image_or_repeats_backup(self):
        candidate = self.root / '.releases' / 'candidate'
        (candidate / 'deploy').mkdir(parents=True)
        (candidate / 'scripts').mkdir()
        (self.root / 'scripts').mkdir()
        (candidate / 'rsctf').write_text('new launcher')
        image = 'ghcr.io/dimasma0305/rsctf@sha256:' + 'a' * 64
        self.installation.values = {'RSCTF_IMAGE': IMAGE}
        self.installation.project = 'rsctf-fixture'
        state = {'candidate': str(candidate), 'image': image, 'phase': 'cutover', 'sourceImage': IMAGE}
        state_path = self.root / '.rsctf-update.json'
        manage.private_json(state_path, state)
        next_install = type('Candidate', (), {'environment': {}})()
        with patch.object(manage, 'Installation', return_value=next_install), patch.object(manage, 'backup') as backup:
            with patch.object(manage, 'run', side_effect=RuntimeError('injected migration failure')):
                with self.assertRaisesRegex(RuntimeError, 'migration failure'):
                    manage.update(self.installation)
            self.assertEqual(json.loads(state_path.read_text())['phase'], 'cutover')
            self.assertEqual(manage.read_env(self.installation.env_path)['RSCTF_IMAGE'], IMAGE)
            with patch.object(manage, 'run') as run:
                manage.update(self.installation)
                self.assertIn('--state-file', run.call_args.args[0])
            backup.assert_not_called()
        self.assertEqual(self.installation.events, [])
        self.assertFalse(state_path.exists())
        self.assertEqual(manage.read_env(self.installation.env_path)['RSCTF_IMAGE'], image)

    def test_schedule_preserves_other_jobs_and_replaces_own_job(self):
        existing = '15 2 * * * unrelated-command\n'
        saved = []
        def write(args, **kwargs):
            saved.append(kwargs['input'].decode())
        with patch.object(manage.shutil, 'which', return_value='/usr/bin/crontab'), patch.object(manage, 'run', side_effect=write):
            with patch.object(manage.subprocess, 'run', return_value=subprocess.CompletedProcess([], 0, existing, '')):
                manage.schedule(self.installation, True, '03:00')
            self.assertTrue(saved[-1].startswith(existing))
            self.assertIn('backup --keep 7', saved[-1])
            with patch.object(manage.subprocess, 'run', return_value=subprocess.CompletedProcess([], 0, saved[-1], '')):
                manage.schedule(self.installation, False, '03:00')
            self.assertEqual(saved[-1], existing)


@unittest.skipUnless(os.environ.get('RSCTF_MANAGE_DOCKER_TEST') == '1', 'opt-in isolated Docker/PostgreSQL drill')
class DockerRestore(unittest.TestCase):
    def test_release_inventory_for_two_replicas_on_a_disposable_project(self):
        with tempfile.TemporaryDirectory(prefix='rsctf-replica-check-') as temporary:
            compose = Path(temporary) / 'compose.yml'
            project = 'rsctf-replica-check-' + manage.uuid.uuid4().hex[:12]
            compose.write_text(json.dumps({'services': {'web': {
                'image': IMAGE, 'network_mode': 'none', 'read_only': True,
                'cap_drop': ['ALL'], 'mem_limit': '128m', 'cpus': 0.25, 'pids_limit': 32,
                'entrypoint': ['python3', '-c', 'import time; time.sleep(300)'],
                'healthcheck': {'test': ['CMD', 'python3', '-c', 'pass'], 'interval': '1s'},
            }}}))
            command = ['docker', 'compose', '--project-name', project, '-f', compose]
            try:
                manage.output([*command, 'up', '-d', '--wait', '--wait-timeout', '60', '--scale', 'web=2'])
                # Exercise the real CLI templates with the fixture's published
                # OCI labels. Deployment evidence must use an independent release record.
                metadata = manage.output(['docker', 'image', 'inspect', '--format',
                    '{{index .Config.Labels "org.opencontainers.image.version"}} '
                    '{{index .Config.Labels "org.opencontainers.image.revision"}}', IMAGE])
                version, revision = metadata.split()
                profile = manage.services.Profile(dict(
                    schemaVersion=1, name='fixture',
                    services={'web': dict(provider='compose', project=project, service='web')},
                    release=dict(image=IMAGE, version=version, revision=revision, replicas={'web': 2})))
                with patch('sys.stdout', new_callable=io.StringIO) as stdout:
                    profile.run('doctor')
                    self.assertIn('Verified 2 replicas', stdout.getvalue())
                manage.output([*command, 'up', '-d', '--wait', '--wait-timeout', '60', '--scale', 'web=1'])
                with patch('sys.stdout', new_callable=io.StringIO) as stdout, self.assertRaises(RuntimeError):
                    profile.run('doctor')
                self.assertIn('Expected 2 distinct replicas', stdout.getvalue())
            finally:
                manage.output([*command, 'down', '--timeout', '5'])

    def test_database_files_ownership_and_new_project_restore(self):
        with tempfile.TemporaryDirectory(prefix='rsctf-manage-docker-') as temporary:
            root = Path(temporary) / 'installation'
            deploy = root / 'deploy'
            deploy.mkdir(parents=True)
            project = 'rsctf-maintenance-test-' + manage.uuid.uuid4().hex[:10]
            # Real PostgreSQL and file volume; a sleeping app fixture isolates the
            # backup lifecycle from this host's missing IPv6 REJECT kernel module.
            compose = {'services': {
                'db': {'image': 'postgres:18.4-alpine3.24', 'environment': {'POSTGRES_USER': 'rsctf', 'POSTGRES_DB': 'rsctf', 'POSTGRES_PASSWORD': 'disposable-fixture'},
                       'healthcheck': {'test': ['CMD', 'pg_isready', '-h', '127.0.0.1', '-U', 'rsctf'], 'interval': '1s', 'retries': 30}, 'volumes': ['postgres_data:/var/lib/postgresql']},
                'redis': {'image': 'redis:7-alpine'},
                'rsctf': {'image': '${RSCTF_IMAGE}', 'init': True, 'restart': 'unless-stopped', 'healthcheck': {'test': ['CMD', 'python3', '-c', 'pass'], 'interval': '1s'}, 'entrypoint': ['python3', '-c', 'import time; time.sleep(3600)'],
                          'environment': {'RSCTF_ROLE': 'all', 'RSCTF_STORAGE_BACKEND': 'local', 'RSCTF_CONTAINER_BACKEND': 'none'}, 'volumes': ['files_data:/data/files']}},
                'volumes': {'postgres_data': {}, 'files_data': {}}}
            (deploy / 'compose.yml').write_text(json.dumps(compose))
            (deploy / 'release.env').write_text(f'RSCTF_RELEASE_VERSION=v0.1.156\nRSCTF_RELEASE_IMAGE={IMAGE}\n')
            (deploy / '.env').write_text(f'COMPOSE_PROJECT_NAME={project}\nCOMPOSE_FILE=compose.yml\nRSCTF_IMAGE={IMAGE}\n')
            original = manage.Installation(root)
            restored = None
            try:
                startup = subprocess.run(original.command + ['up', '-d', '--wait'], cwd=original.deploy, env=original.environment, capture_output=True, text=True)
                if startup.returncode:
                    self.fail(startup.stderr + original.read('logs', '--tail', '30', 'db', 'rsctf'))
                original.call('exec', '-T', 'db', 'psql', '-U', 'rsctf', '-c', "CREATE TABLE evidence(value text); INSERT INTO evidence VALUES ('survives restore');", stdout=subprocess.DEVNULL)
                original.call('exec', '-T', 'rsctf', 'python3', '-c', "import os; p='/data/files/evidence.txt'; open(p,'w').write('uploaded evidence'); os.chown(p,1234,2345); os.chmod(p,0o640)")
                saved = manage.backup(original)
                with tarfile.open(saved / 'files.tar') as handle:
                    evidence = next(member for member in handle if member.name.endswith('evidence.txt'))
                    self.assertEqual((evidence.uid, evidence.gid), (1234, 2345))
                self.assertTrue(original.runtime()['State']['Running'])
                destination = Path(temporary) / 'recovered'
                def fixture_download(target, version=None):
                    shutil.copytree(root / 'deploy', target / 'deploy', ignore=shutil.ignore_patterns('.env'))
                with patch.object(manage, 'download', side_effect=fixture_download):
                    manage.restore(saved, destination, 8081)
                restored = manage.Installation(destination)
                self.assertNotEqual(restored.project, original.project)
                profile = manage.services.discover(destination, None)
                self.assertEqual(profile.services['rsctf'].project, restored.project)
                profile.run('status')
                result = restored.read('exec', '-T', 'db', 'psql', '-U', 'rsctf', '-Atc', 'SELECT value FROM evidence')
                self.assertEqual(result.strip(), 'survives restore')
                result = restored.read('exec', '-T', 'rsctf', 'python3', '-c', "import os,json; p='/data/files/evidence.txt'; s=os.stat(p); print(json.dumps([open(p).read(),s.st_uid,s.st_gid,s.st_mode & 0o777]))")
                self.assertEqual(json.loads(result), ['uploaded evidence', 1234, 2345, 0o640])
                self.assertTrue(original.runtime()['State']['Running'])
            finally:
                if restored: restored.call('down', '--volumes', stdout=subprocess.DEVNULL)
                else:
                    destination = Path(temporary) / 'recovered'
                    if (destination / 'deploy/.env').exists():
                        manage.Installation(destination).call('down', '--volumes', stdout=subprocess.DEVNULL)
                original.call('down', '--volumes', stdout=subprocess.DEVNULL)


if __name__ == '__main__':
    os.umask(0o077)
    unittest.main()
