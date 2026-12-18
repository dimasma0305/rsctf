import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, resolve } from "node:path";
import test from "node:test";

import {
  developmentBackendEnvironment,
  developmentDockerCommand,
  developmentFrontendHost,
  developmentManifest,
  developmentPorts,
  developmentWorkers,
  loadOrCreateDevelopmentSecrets,
  parseDevelopmentPort,
  prepareCheckerDirectories,
  publishRootlessAliases,
  sanitizedBaseEnvironment,
  waitForBackendRemoval,
} from "../../../scripts/dev.mjs";

const root = resolve(import.meta.dirname, "../../..");
const compose = readFileSync(
  join(root, "deploy/compose.development.yml"),
  "utf8",
);
const publicCompose = readFileSync(
  join(root, "deploy/compose.development.public.yml"),
  "utf8",
);
const fullRuntimeCompose = readFileSync(join(root, "compose.dev.yml"), "utf8");
const developmentRuntimeImage = readFileSync(
  join(root, "deploy/Dockerfile.development-runtime"),
  "utf8",
);
const runner = readFileSync(join(root, "scripts/dev.mjs"), "utf8");
const viteConfig = readFileSync(join(root, "web/vite.config.mts"), "utf8");
const guide = readFileSync(
  join(root, "docs/reference/source-development.md"),
  "utf8",
);

test("source development dependencies are isolated and loopback-only", () => {
  assert.match(compose, /^name: rsctf-source-dev$/m);
  assert.match(compose, /127\.0\.0\.1:\$\{RSCTF_DEV_DB_PORT:-55432\}:5432/);
  assert.match(compose, /127\.0\.0\.1:\$\{RSCTF_DEV_REDIS_PORT:-56379\}:6379/);
  assert.match(compose, /^  db:$/m);
  assert.match(compose, /^  redis:$/m);
  assert.doesNotMatch(
    compose,
    /docker\.sock|network_mode|external:|rsctf:\s*$/m,
  );
});

test("full-runtime development mounts one local binary cache without publishing an image", () => {
  assert.match(fullRuntimeCompose, /path: deploy\/compose\.development\.yml/);
  assert.match(fullRuntimeCompose, /\.\/\.git\/rsctf-target\/debug/);
  assert.match(fullRuntimeCompose, /\/opt\/rsctf-debug:ro/);
  assert.match(fullRuntimeCompose, /127\.0\.0\.1:\$\{RSCTF_DEV_BACKEND_PORT:-18080\}:8080/);
  assert.match(fullRuntimeCompose, /no-new-privileges:true/);
  assert.match(fullRuntimeCompose, /NET_ADMIN/);
  assert.match(fullRuntimeCompose, /rsctf-source-dev-ad/);
  assert.match(developmentRuntimeImage, /^ARG DEV_BASE=ubuntu:24\.04@sha256:[0-9a-f]{64}$/m);
  assert.match(developmentRuntimeImage, /^FROM \$\{DEV_BASE\}$/m);
  assert.doesNotMatch(developmentRuntimeImage, /cargo|rustc/);
  assert.match(developmentRuntimeImage, /ENTRYPOINT \["\/opt\/rsctf-debug\/rsctf"\]/);
});

test("multiple network IPs are supported by the standard installer, Compose and Helm", () => {
  for (const path of [".env.example", "deploy/.env.example", "scripts/install.sh", "deploy/compose.yml", "deploy/compose.roles.yml", "charts/rsctf/templates/configmap.yaml"]) {
    assert.match(readFileSync(join(root, path), "utf8"), /RSCTF_NETWORK_IPS/, path);
  }
  const schema = JSON.parse(readFileSync(join(root, "charts/rsctf/values.schema.json"), "utf8"));
  assert.equal(schema.properties.config.properties.networkIps.maxItems, 16);
});

test("private LAN alias publishes both ports on the same development backend", () => {
  const primary = "http://100.85.0.2";
  const aliases = ["192.168.70.5", "192.168.70.7"];
  const interfaces = { vpn: [{ address: "100.85.0.2" }], lan: aliases.map(address => ({ address })) };
  const options = {
    RSCTF_WORKER_ALLOW_HTTP: "true",
    RSCTF_DEV_RUNTIME: "docker",
    RSCTF_WORKER_PUBLIC_ENDPOINT: "100.85.0.2:9443",
    RSCTF_WORKER_TRUSTED_CIDRS: "100.85.0.0/16,192.168.70.0/24",
    RSCTF_NETWORK_IPS: aliases.join(", "),
  };
  const workers = developmentWorkers(options, primary, interfaces);
  const { args } = developmentDockerCommand({
    ...workers, RSCTF_STORAGE_ROOT: "/tmp/files", RSCTF_AD_VPN_LISTEN_PORT: "51821",
    RSCTF_AD_VPN_SERVER_ENDPOINT: "100.85.0.2:51821",
  }, "/tmp/debug");
  for (const host of ["100.85.0.2", ...aliases]) {
    assert.ok(args.includes(`${host}:9443:9443`));
    assert.ok(args.includes(`${host}:51821:51821/udp`));
  }
  for (const invalid of ["100.85.0.2", "192.168.70.6", aliases[0] + ":9443", "0.0.0.0", aliases[0] + "/path", "192.168.70.5,192.168.70.5"]) {
    assert.throws(() => developmentWorkers({ ...options, RSCTF_NETWORK_IPS: invalid }, primary, interfaces));
  }
  assert.throws(() => developmentWorkers({ ...options, RSCTF_WORKER_TRUSTED_CIDRS: "100.85.0.0/16" }, primary, interfaces));
  const vpnOnly = developmentWorkers({ ...options, RSCTF_WORKER_ALLOW_HTTP: "false" }, primary, interfaces);
  assert.equal(vpnOnly.RSCTF_NETWORK_IPS, aliases.join(","));
  assert.equal(vpnOnly.RSCTF_WORKER_LISTEN, undefined);
});

test("rootless aliases share the primary loopback port and release only their own mappings", () => {
  const { args, forwards } = developmentDockerCommand({
    RSCTF_STORAGE_ROOT: "/tmp/files", RSCTF_AD_VPN_LISTEN_PORT: "51821",
    RSCTF_AD_VPN_SERVER_ENDPOINT: "100.85.0.2:51821", RSCTF_NETWORK_IPS: "192.168.70.5,192.168.70.6",
  }, "/tmp/debug", true);
  assert.ok(!args.includes("192.168.70.5:51821:51821/udp"));
  assert.equal(forwards.length, 2);
  const ports = [{ id: 5, spec: { proto: "udp4", parentIP: "100.85.0.2", parentPort: 51821, childIP: "127.0.0.1", childPort: 51821 } }];
  let rejectSecond = false;
  const run = (binary, [, operation, option, mapping]) => {
    assert.equal(binary, "rootlessctl");
    if (operation === "list-ports") return { status: 0, stdout: ports.map(p => JSON.stringify(p)).join("\n") };
    if (operation === "remove-ports") {
      ports.splice(ports.findIndex(p => p.id === Number(option)), 1);
      return { status: 0, stdout: "" };
    }
    assert.match(mapping, /^192\.168\.70\.[56]:51821:51821\/udp4$/);
    if (rejectSecond && ports.length === 2) return { status: 1 };
    const port = { id: 5 + ports.length, spec: { parentIP: mapping.split(":")[0] } };
    ports.push(port);
    return { status: 0, stdout: JSON.stringify(port) };
  };
  const env = { XDG_RUNTIME_DIR: "/tmp" };
  const close = publishRootlessAliases(env, forwards, run);
  assert.equal(ports.length, 3);
  close();
  assert.deepEqual(ports.map(p => p.id), [5]);
  rejectSecond = true;
  assert.throws(() => publishRootlessAliases(env, forwards, run), /add-ports failed/);
  assert.deepEqual(ports.map(p => p.id), [5]);
});

test("private workers require opt-in, trusted local IP and a matching endpoint", () => {
  const ip = "192.168.70.5";
  const origin = `http://${ip}:8181`;
  const interfaces = { lan0: [{ address: ip }] };
  const options = {
    RSCTF_WORKER_ALLOW_HTTP: "true",
    RSCTF_WORKER_TRUSTED_CIDRS: "10.0.0.0/8, 192.168.70.0/24",
    RSCTF_WORKER_PUBLIC_ENDPOINT: `${ip}:12000`,
  };
  const config = developmentWorkers(options, origin, interfaces);
  assert.equal(config.RSCTF_WORKER_LISTEN, options.RSCTF_WORKER_PUBLIC_ENDPOINT);
  assert.equal(config.RSCTF_WORKER_SERVER_NAME, ip);
  assert.equal(config.RSCTF_WORKER_TRUSTED_CIDRS, "10.0.0.0/8,192.168.70.0/24");
  for (const enabled of [undefined, "false"]) {
    assert.deepEqual(developmentWorkers({ ...options, RSCTF_WORKER_ALLOW_HTTP: enabled }, origin, interfaces), {});
  }
  assert.throws(() => developmentWorkers(options, origin, {}));
  for (const value of ["", "0.0.0.0/0", "192.168.0.0/15", "10.0.0.0/8", "192.168.70.0/24,invalid"]) {
    assert.throws(() => developmentWorkers({ ...options, RSCTF_WORKER_TRUSTED_CIDRS: value }, origin, interfaces));
  }
  for (const value of [undefined, "0.0.0.0:5000", `${ip}:0`, `${ip}:65536`, `${ip}:8181`]) {
    assert.throws(() => developmentWorkers({ ...options, RSCTF_WORKER_PUBLIC_ENDPOINT: value }, origin, interfaces));
  }
});

test("service manifests record runtime targets without inherited credentials", () => {
  const environment = {
    RSCTF_DEV_SYSTEMD_UNIT: "custom-preview.service",
    RSCTF_DEV_SYSTEMD_SCOPE: "system",
    DOCKER_HOST: "unix:///run/user/42/custom.sock",
    RSCTF_JWT_SECRET: "sensitive",
  };
  const ports = { backend: 23001, frontend: 23002 };
  const profile = developmentManifest(environment, ports, "127.0.0.1", "http://10.0.0.7:81",
    { RSCTF_WORKER_LISTEN: "10.0.0.7:22345", RSCTF_WORKER_CA_KEY: "sensitive" }, true);
  assert.equal(profile.defaultService, "app");
  assert.deepEqual(profile.services.app, {
    provider: "systemd", scope: "system", unit: environment.RSCTF_DEV_SYSTEMD_UNIT, restart: true,
  });
  assert.equal(profile.services.api.port, ports.backend);
  assert.equal(profile.services.frontend.port, ports.frontend);
  assert.equal(profile.services.http.port, 81);
  assert.equal(profile.services.worker.port, 22345);
  assert.equal(profile.services.postgres.dockerHost, environment.DOCKER_HOST);
  assert.equal(profile.services.redis.service, "redis");
  assert.equal(profile.services.gateway.service, "source-dev-gateway");
  assert.doesNotMatch(JSON.stringify(profile), /sensitive/);
  const interactive = developmentManifest({}, ports, "127.0.0.1", "http://localhost:23002", {}, false);
  assert.deepEqual(Object.keys(interactive.services), ["api", "frontend", "postgres", "redis"]);
  assert.equal(interactive.defaultService, undefined);
});

test("development runner rejects invalid and colliding ports", () => {
  assert.equal(parseDevelopmentPort("PORT", undefined, 63000), 63000);
  assert.equal(parseDevelopmentPort("PORT", "18080", 63000), 18080);
  assert.throws(
    () => parseDevelopmentPort("PORT", "0", 63000),
    /1024 through 65535/,
  );
  assert.throws(
    () => parseDevelopmentPort("PORT", "12.5", 63000),
    /1024 through 65535/,
  );
  assert.throws(
    () => developmentPorts({ RSCTF_DEV_BACKEND_PORT: "63000" }),
    /must be distinct/,
  );
});

test("development frontend binding is explicit and never wildcard", () => {
  assert.equal(developmentFrontendHost({}), "127.0.0.1");
  assert.equal(
    developmentFrontendHost({ RSCTF_DEV_FRONTEND_HOST: "172.1.0.1" }),
    "172.1.0.1",
  );
  assert.throws(
    () => developmentFrontendHost({ RSCTF_DEV_FRONTEND_HOST: "0.0.0.0" }),
    /explicit IPv4 interface address/,
  );
  assert.throws(
    () => developmentFrontendHost({ RSCTF_DEV_FRONTEND_HOST: "example.com" }),
    /explicit IPv4 interface address/,
  );
});

test("development gateway exposes the backend health contract", () => {
  assert.match(viteConfig, /'\/healthz': TARGET/);
});

test("development API proxy carries BYOC WebSocket upgrades", () => {
  assert.match(viteConfig, /'\/api':\s*\{[\s\S]*?target: TARGET,[\s\S]*?ws: true/);
});

test("public development gateway preserves Traefik's authenticated client address", () => {
  assert.match(
    publicCompose,
    /X-Forwarded-For: \{http\.request\.header\.X-Real-IP\}/,
  );
});

test("development hub proxy preserves the browser origin for CSRF validation", () => {
  assert.match(viteConfig, /'\/hub':\s*\{[\s\S]*?changeOrigin: false,[\s\S]*?ws: true/);
  assert.doesNotMatch(viteConfig, /headers:\s*\{\s*origin:/);
  assert.doesNotMatch(viteConfig, /rewriteWsOrigin:\s*true/);
});

test("development environment cannot inherit production RSCTF or Vite settings", () => {
  const directory = mkdtempSync(join(tmpdir(), "rsctf-source-dev-env-"));
  try {
    const secrets = loadOrCreateDevelopmentSecrets(directory);
    const environment = developmentBackendEnvironment({
      directory,
      secrets,
      ports: { backend: 18080, frontend: 16300, postgres: 15432, redis: 16379 },
      environment: {
        PATH: process.env.PATH,
        RSCTF_DATABASE_URL: "postgres://production.invalid/production",
        RSCTF_JWT_SECRET: "production-secret-must-not-pass-through",
        RSCTF_CONTAINER_BACKEND: "docker",
        RSCTF_ROLE: "all",
        VITE_BACKEND_URL: "https://production.invalid",
      },
    });
    assert.equal(environment.PATH, process.env.PATH);
    assert.equal(
      environment.RSCTF_DATABASE_URL,
      "postgres://rsctf_dev:rsctf_dev@127.0.0.1:15432/rsctf_dev",
    );
    assert.equal(environment.RSCTF_JWT_SECRET, secrets.jwtSecret);
    assert.equal(environment.RSCTF_CONTAINER_BACKEND, "none");
    assert.equal(environment.RSCTF_ROLE, "development");
    assert.equal(environment.RSCTF_DB_MAX_CONNECTIONS, "29");
    assert.equal(environment.RSCTF_BIND, "127.0.0.1:18080");
    assert.equal(environment.RSCTF_PUBLIC_URL, "http://localhost:16300");
    assert.equal(environment.RSCTF_DEV_HONEYPOT_PROXY_IP, "");
    const source = { RSCTF_DEV_HONEYPOT_PROXY_IP: "192.0.2.1" };
    const proxied = developmentBackendEnvironment({ directory, secrets, environment: source });
    assert.equal(proxied.RSCTF_DEV_HONEYPOT_PROXY_IP, "192.0.2.1");
    assert.equal(proxied.RSCTF_TRUSTED_PROXY_CIDRS, "");
    for (const invalid of [
      { ...source, RSCTF_DEV_FRONTEND_HOST: "192.0.2.2" },
      { ...source, RSCTF_DEV_HONEYPOT_PROXY_IP: "192.0.2.1/24" },
    ]) {
      assert.throws(() => developmentBackendEnvironment({ directory, secrets, environment: invalid }), /relay mode/);
    }
    assert.equal(environment.RSCTF_TRAFFIC_CAPTURE_ENABLED, "false");
    assert.equal(environment.RSCTF_AD_VPN_ENABLED, "false");
    assert.equal(environment.VITE_BACKEND_URL, undefined);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("Docker restart waits through cleanup, without touching another container", async () => {
  const environment = { RSCTF_CONTAINER_BACKEND: "docker", DOCKER_HOST: "unix:///run/test.sock" };
  let calls = 0;
  await waitForBackendRemoval(environment, (command, args, options) => {
    assert.equal(command, "docker");
    assert.deepEqual(args, [
      "container", "ls", "--all", "--quiet", "--filter", "name=^/rsctf-source-dev-live$",
    ]);
    assert.equal(options.env, environment);
    return { status: 0, stdout: ++calls === 1 ? "previous-id\n" : "" };
  });
  assert.equal(calls, 2);
  await assert.rejects(waitForBackendRemoval(environment, () => ({ status: 0, stdout: "busy" }), 0), /timed out/);
  await assert.rejects(waitForBackendRemoval(environment, () => ({ status: 1, stdout: "" })), /cannot check/);
  await waitForBackendRemoval({ RSCTF_CONTAINER_BACKEND: "none" }, () => assert.fail("preview used Docker"));
});

test("development Git access requires three explicit read-only file mounts", () => {
  const directory = mkdtempSync(join(tmpdir(), "rsctf-dev-git-"));
  try {
    const environment = {
      RSCTF_DEV_RUNTIME: "docker",
      RSCTF_DEV_GIT_CONFIG: join(directory, "config"),
      RSCTF_DEV_GIT_IDENTITY: join(directory, "identity"),
      RSCTF_DEV_GIT_KNOWN_HOSTS: join(directory, "known_hosts"),
    };
    const live = developmentBackendEnvironment({ directory, environment });
    const command = () => developmentDockerCommand(live, "/build/debug");
    assert.throws(command, /RSCTF_DEV_GIT_CONFIG/);
    writeFileSync(environment.RSCTF_DEV_GIT_CONFIG, "");
    writeFileSync(environment.RSCTF_DEV_GIT_IDENTITY, "", { mode: 0o600 });
    assert.throws(command, /RSCTF_DEV_GIT_KNOWN_HOSTS/);
    writeFileSync(environment.RSCTF_DEV_GIT_KNOWN_HOSTS, "");
    const { args, env } = command();
    for (const [key, destination] of [
      ["RSCTF_DEV_GIT_CONFIG", "/etc/gitconfig"],
      ["RSCTF_DEV_GIT_IDENTITY", "/run/rsctf-git/identity"],
      ["RSCTF_DEV_GIT_KNOWN_HOSTS", "/run/rsctf-git/known_hosts"],
    ]) {
      assert.ok(args.includes(`type=bind,src=${environment[key]},dst=${destination},readonly`));
      assert.equal(env[key], undefined);
    }
    assert.match(developmentRuntimeImage, /openssh-client/);
    assert.throws(() => developmentDockerCommand({ ...live, RSCTF_DEV_GIT_IDENTITY: directory }, "/build/debug"),
      /RSCTF_DEV_GIT_IDENTITY/);
    environment.RSCTF_DEV_RUNTIME = "preview";
    assert.equal(developmentBackendEnvironment({ directory, environment }).RSCTF_DEV_GIT_IDENTITY, undefined);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("live development starts the scheduler and Docker together only by explicit opt-in", () => {
  const directory = mkdtempSync(join(tmpdir(), "rsctf-source-dev-runtime-"));
  try {
    const environment = {
      RSCTF_DEV_RUNTIME: "docker",
      RSCTF_ROLE: "web",
      RSCTF_CONTAINER_BACKEND: "none",
      RSCTF_DATABASE_URL: "postgres://production.invalid/production",
      RSCTF_AD_VPN_ENABLED: "false",
      RSCTF_AD_VPN_REQUIRED: "false",
      RSCTF_EVENT_VPN_CREDENTIAL_KEY: "unrelated-production-key",
      DOCKER_HOST: "unix:///run/user/1000/dev.sock",
    };
    const live = developmentBackendEnvironment({ directory, environment });
    assert.equal(live.RSCTF_ROLE, "all");
    assert.equal(live.RSCTF_DEV_PLAYTEST_SCOPE, undefined);
    assert.equal(live.RSCTF_ALLOW_COMPETITION_HISTORY_PURGE, undefined);
    const purge = developmentBackendEnvironment({
      directory, environment: { ...environment, RSCTF_DEV_ALLOW_COMPETITION_HISTORY_PURGE: "true" },
    });
    assert.equal(developmentDockerCommand(purge, "/build/debug").env.RSCTF_ALLOW_COMPETITION_HISTORY_PURGE, "true");
    const scope = "7:9:playtest-admin:2,4,6";
    const optIn = { ...environment, RSCTF_DEV_PLAYTEST_SCOPE: scope };
    const opted = developmentBackendEnvironment({ directory, environment: optIn });
    assert.equal(developmentDockerCommand(opted, "/build/debug").env.RSCTF_DEV_PLAYTEST_SCOPE, scope);
    const previewOnly = developmentBackendEnvironment({
      directory, environment: { ...optIn, RSCTF_DEV_RUNTIME: "preview" },
    });
    assert.equal(previewOnly.RSCTF_DEV_PLAYTEST_SCOPE, undefined);
    assert.equal(live.RSCTF_CONTAINER_BACKEND, "docker");
    assert.equal(live.RSCTF_DB_MAX_CONNECTIONS, "35");
    assert.equal(live.RSCTF_AD_VPN_SERVICES_NETWORK, "rsctf-source-dev-ad");
    assert.equal(live.RSCTF_AD_VPN_SERVICES_CIDR, "10.13.41.0/24");
    environment.RSCTF_DEV_AD_CIDR = "10.25.32.0/24";
    assert.equal(developmentBackendEnvironment({ directory, environment }).RSCTF_AD_VPN_SERVICES_CIDR, "10.25.32.0/24");
    assert.equal(live.DOCKER_HOST, environment.DOCKER_HOST);
    assert.match(live.RSCTF_DATABASE_URL, /@127\.0\.0\.1:\d+\/rsctf_dev$/);
    assert.equal(live.RSCTF_AD_VPN_ENABLED, "true");
    assert.equal(live.RSCTF_AD_VPN_REQUIRED, "true");
    assert.equal(live.RSCTF_AD_VPN_SERVER_ENDPOINT, "127.0.0.1:51821");
    assert.equal(live.RSCTF_EVENT_VPN_CREDENTIAL_KEY, loadOrCreateDevelopmentSecrets(directory).eventVpnCredentialKey);
    assert.equal(live.RSCTF_TRAFFIC_CAPTURE_ENABLED, "false");
    const { args, env } = developmentDockerCommand(live, "/build/debug");
    assert.equal(env.RSCTF_BIND, "0.0.0.0:8080");
    assert.equal(env.RSCTF_REDIS_URL, "redis://redis:6379");
    assert.match(env.RSCTF_DATABASE_URL, /@db:5432\/rsctf_dev$/);
    assert.ok(args.includes("127.0.0.1:18080:8080"));
    assert.ok(args.includes("127.0.0.1:51821:51821/udp"));
    assert.ok(args.includes("net.ipv4.ip_forward=1"));
    assert.ok(args.includes("RSCTF_EVENT_VPN_CREDENTIAL_KEY"));
    assert.ok(!args.join(" ").includes(live.RSCTF_EVENT_VPN_CREDENTIAL_KEY));
    assert.ok(args.includes("rsctf-source-dev-ad"));
    assert.ok(args.includes("rsctf-source-dev_default"));
    assert.ok(args.includes("type=bind,src=/run/user/1000/dev.sock,dst=/var/run/docker.sock"));
    assert.ok(args.includes(`type=bind,src=${join("/build/debug", "rsctf")},dst=/opt/rsctf-debug/rsctf,readonly`));
    assert.match(args.at(-1), /install -m 0555 .*&& exec \/usr\/local\/bin\/rsctf/);
    assert.ok(args.includes("RSCTF_JWT_SECRET"));
    assert.ok(!args.join(" ").includes(live.RSCTF_JWT_SECRET));
    assert.ok(!args.includes("--privileged"));
    assert.ok(!args.includes("host"));
    assert.throws(() => developmentDockerCommand({ ...live, DOCKER_HOST: "tcp://remote" }, "/build/debug"),
      /local Docker Unix socket/);
    environment.RSCTF_DEV_RUNTIME = "preview";
    const preview = developmentBackendEnvironment({ directory, environment });
    assert.equal(preview.RSCTF_ROLE, "development");
    assert.equal(preview.RSCTF_CONTAINER_BACKEND, "none");
    assert.equal(preview.RSCTF_AD_VPN_SERVICES_NETWORK, undefined);
    assert.equal(preview.RSCTF_AD_VPN_REQUIRED, "false");
    assert.equal(preview.RSCTF_EVENT_VPN_CREDENTIAL_KEY, undefined);
    assert.equal(preview.RSCTF_JWT_SECRET, live.RSCTF_JWT_SECRET);
    environment.RSCTF_DEV_RUNTIME = "doker";
    assert.throws(() => developmentBackendEnvironment({ directory, environment }), /RSCTF_DEV_RUNTIME/);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("Docker checker traversal preserves private files, revision contents and symlink targets",
  { skip: process.platform === "win32" }, () => {
    const directory = mkdtempSync(join(tmpdir(), "rsctf-source-dev-checker-"));
    try {
      const files = join(directory, "files");
      const revisions = join(files, "checkers", "1", "notes", "revisions");
      const privatePath = join(files, "uploads");
      const mode = (path) => statSync(path).mode & 0o777;
      mkdirSync(join(revisions, "revision"), { recursive: true, mode: 0o700 });
      mkdirSync(privatePath, { mode: 0o700 });
      symlinkSync(privatePath, join(files, "checkers", "1", "external"));
      prepareCheckerDirectories(directory);
      prepareCheckerDirectories(directory);
      for (const path of [files, join(files, "checkers"), join(files, "checkers", "1"),
        join(files, "checkers", "1", "notes"), revisions]) assert.equal(mode(path), 0o711);
      assert.equal(mode(directory), 0o700);
      assert.equal(mode(privatePath), 0o700);
      assert.equal(mode(join(revisions, "revision")), 0o700);
    } finally {
      rmSync(directory, { recursive: true, force: true });
    }
  });

test("WireGuard profiles and Docker use the same private endpoint behind a web gateway", () => {
  const directory = mkdtempSync(join(tmpdir(), "rsctf-vpn-bind-"));
  try {
    const environment = {
      RSCTF_DEV_RUNTIME: "docker",
      RSCTF_DEV_PUBLIC_URL: "http://100.75.40.2",
      RSCTF_DEV_FRONTEND_HOST: "127.0.0.1",
    };
    const resolveLive = () => developmentBackendEnvironment({ directory, environment });
    assert.equal(resolveLive().RSCTF_AD_VPN_SERVER_ENDPOINT, "100.75.40.2:51821");
    environment.RSCTF_DEV_PUBLIC_URL = "https://ctf.example.test";
    assert.throws(resolveLive, /RSCTF_DEV_VPN_BIND_IP/);
    for (const ip of ["0.0.0.0", "203.0.113.3", "10.1.1.1:80", "::"]) {
      environment.RSCTF_DEV_VPN_BIND_IP = ip;
      assert.throws(resolveLive, /RSCTF_DEV_VPN_BIND_IP/);
    }
    environment.RSCTF_DEV_VPN_BIND_IP = "192.168.1.40";
    environment.RSCTF_DEV_VPN_PORT = "52000";
    const { args, env } = developmentDockerCommand(resolveLive(), "/build/debug");
    assert.equal(env.RSCTF_AD_VPN_SERVER_ENDPOINT, "192.168.1.40:52000");
    assert.deepEqual(args.filter(arg => arg.endsWith("/udp")), ["192.168.1.40:52000:52000/udp"]);
    environment.RSCTF_DEV_VPN_PORT = "0";
    assert.throws(resolveLive, /RSCTF_DEV_VPN_PORT/);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("existing dev identities survive VPN setup and missing keys are never regenerated", () => {
  const directory = mkdtempSync(join(tmpdir(), "rsctf-vpn-secrets-"));
  try {
    const file = join(directory, "secrets.json");
    const legacy = { jwtSecret: "a".repeat(64), identityHashKey: "b".repeat(64), bootstrapToken: "c".repeat(64) };
    writeFileSync(file, JSON.stringify({ schemaVersion: 1, ...legacy }));
    const upgraded = loadOrCreateDevelopmentSecrets(directory);
    assert.deepEqual(upgraded, { ...legacy, schemaVersion: 2, eventVpnCredentialKey: upgraded.eventVpnCredentialKey });
    assert.match(upgraded.eventVpnCredentialKey, /^[a-f0-9]{64}$/);
    assert.deepEqual(loadOrCreateDevelopmentSecrets(directory), upgraded);
    writeFileSync(file, JSON.stringify({ schemaVersion: 2, ...legacy }));
    assert.throws(() => loadOrCreateDevelopmentSecrets(directory), /invalid/);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("development secrets are stable, private, and independent", () => {
  const directory = mkdtempSync(join(tmpdir(), "rsctf-source-dev-secrets-"));
  try {
    const first = loadOrCreateDevelopmentSecrets(directory);
    const second = loadOrCreateDevelopmentSecrets(directory);
    assert.deepEqual(second, first);
    assert.equal(
      new Set([first.jwtSecret, first.identityHashKey, first.bootstrapToken, first.eventVpnCredentialKey])
        .size,
      4,
    );
    assert.equal(statSync(directory).mode & 0o777, 0o700);
    assert.equal(statSync(join(directory, "secrets.json")).mode & 0o777, 0o600);
  } finally {
    rmSync(directory, { recursive: true, force: true });
  }
});

test("development workflow documents hot reload, SSH forwarding, and the release boundary", () => {
  assert.match(runner, /spawnBackend/);
  assert.match(runner, /backendWatchers/);
  assert.match(runner, /bounded-cargo\.sh/);
  assert.match(runner, /rsctf-target/);
  assert.doesNotMatch(runner, /spawn\("cargo"/);
  assert.match(runner, /vite/);
  assert.match(guide, /hot module replacement/i);
  assert.match(guide, /shared bounded Cargo target/i);
  assert.match(guide, /ssh -L 63000:127\.0\.0\.1:63000/);
  assert.match(guide, /node scripts\/dev\.mjs --public/);
  assert.match(
    guide,
    /production deployment must still be.*immutable image digest/is,
  );
  assert.deepEqual(
    sanitizedBaseEnvironment({
      PATH: "/bin",
      RSCTF_DATABASE_URL: "production",
      VITE_BACKEND_URL: "production",
    }),
    { PATH: "/bin" },
  );
});
