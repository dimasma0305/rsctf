#!/usr/bin/env node

import { spawn, spawnSync } from "node:child_process";
import { createHash, randomBytes } from "node:crypto";
import {
  chmodSync,
  existsSync,
  lstatSync,
  mkdirSync,
  readdirSync,
  readFileSync,
  renameSync,
  unlinkSync,
  watch,
  writeFileSync,
} from "node:fs";
import { isIP } from "node:net";
import { homedir, networkInterfaces } from "node:os";
import { dirname, isAbsolute, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

import { trustedWorkerOrigin } from "../web/src/utils/workerNetwork.mjs";

const repositoryRoot = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const composeFile = join(repositoryRoot, "deploy", "compose.development.yml");
const publicComposeFile = join(
  repositoryRoot,
  "deploy",
  "compose.development.public.yml",
);
const stateDirectory = join(repositoryRoot, ".rsctf-dev");
const projectName = "rsctf-source-dev";
const backendContainerName = `${projectName}-live`;
const runtimeImage = `${projectName}-backend:latest`;

const DEFAULT_PORTS = Object.freeze({
  backend: 18080,
  frontend: 63000,
  postgres: 55432,
  redis: 56379,
});

function log(message) {
  process.stdout.write(`[rsctf-dev] ${message}\n`);
}

function fail(message) {
  throw new Error(`[rsctf-dev] ${message}`);
}

export function parseDevelopmentPort(name, value, fallback) {
  const raw =
    value === undefined || value === "" ? String(fallback) : String(value);
  if (!/^\d+$/.test(raw))
    fail(`${name} must be an integer from 1024 through 65535`);
  const port = Number(raw);
  if (!Number.isSafeInteger(port) || port < 1024 || port > 65535) {
    fail(`${name} must be an integer from 1024 through 65535`);
  }
  return port;
}

export function developmentPorts(environment = process.env) {
  const ports = {
    backend: parseDevelopmentPort(
      "RSCTF_DEV_BACKEND_PORT",
      environment.RSCTF_DEV_BACKEND_PORT,
      DEFAULT_PORTS.backend,
    ),
    frontend: parseDevelopmentPort(
      "RSCTF_DEV_FRONTEND_PORT",
      environment.RSCTF_DEV_FRONTEND_PORT,
      DEFAULT_PORTS.frontend,
    ),
    postgres: parseDevelopmentPort(
      "RSCTF_DEV_DB_PORT",
      environment.RSCTF_DEV_DB_PORT,
      DEFAULT_PORTS.postgres,
    ),
    redis: parseDevelopmentPort(
      "RSCTF_DEV_REDIS_PORT",
      environment.RSCTF_DEV_REDIS_PORT,
      DEFAULT_PORTS.redis,
    ),
  };
  if (new Set(Object.values(ports)).size !== Object.keys(ports).length) {
    fail("development ports must be distinct");
  }
  return ports;
}

export function developmentFrontendHost(environment = process.env) {
  const host = environment.RSCTF_DEV_FRONTEND_HOST || "127.0.0.1";
  if (isIP(host) !== 4 || host === "0.0.0.0") {
    fail(
      "RSCTF_DEV_FRONTEND_HOST must be one explicit IPv4 interface address, not a wildcard",
    );
  }
  return host;
}

export function sanitizedBaseEnvironment(environment = process.env) {
  return Object.fromEntries(
    Object.entries(environment).filter(
      ([name]) => !name.startsWith("RSCTF_") && !name.startsWith("VITE_"),
    ),
  );
}

function validSecret(value) {
  return typeof value === "string" && /^[a-f0-9]{64}$/.test(value);
}

function validateSecrets(value) {
  const keys = [value?.jwtSecret, value?.identityHashKey, value?.bootstrapToken];
  if (value?.schemaVersion === 2) keys.push(value.eventVpnCredentialKey);
  if (
    ![1, 2].includes(value?.schemaVersion) ||
    !keys.every(validSecret) ||
    new Set(keys).size !== keys.length
  ) {
    fail(
      ".rsctf-dev/secrets.json is invalid; repair it instead of silently rotating identity data",
    );
  }
  return value;
}

export function loadOrCreateDevelopmentSecrets(directory = stateDirectory) {
  mkdirSync(directory, { recursive: true, mode: 0o700 });
  const directoryMetadata = lstatSync(directory);
  if (!directoryMetadata.isDirectory() || directoryMetadata.isSymbolicLink()) {
    fail(`${directory} must be a real directory, not a symbolic link`);
  }
  chmodSync(directory, 0o700);

  const path = join(directory, "secrets.json");
  let existing;
  if (existsSync(path)) {
    const metadata = lstatSync(path);
    if (!metadata.isFile() || metadata.isSymbolicLink()) {
      fail(`${path} must be a regular file, not a symbolic link`);
    }
    chmodSync(path, 0o600);
    existing = validateSecrets(JSON.parse(readFileSync(path, "utf8")));
    if (existing.schemaVersion === 2) return existing;
  }

  const secrets = {
    ...(existing ?? {
      jwtSecret: randomBytes(32).toString("hex"),
      identityHashKey: randomBytes(32).toString("hex"),
      bootstrapToken: randomBytes(32).toString("hex"),
    }),
    schemaVersion: 2,
    eventVpnCredentialKey: randomBytes(32).toString("hex"),
  };
  const temporary = join(directory, `secrets.${process.pid}.tmp`);
  try {
    writeFileSync(temporary, `${JSON.stringify(secrets, null, 2)}\n`, {
      flag: "wx",
      mode: 0o600,
    });
    renameSync(temporary, path);
  } catch (error) {
    try {
      unlinkSync(temporary);
    } catch (cleanupError) {
      if (cleanupError?.code !== "ENOENT") throw cleanupError;
    }
    throw error;
  }
  return secrets;
}

function canonicalDevelopmentOrigin(value, frontendPort) {
  const raw = value || `http://localhost:${frontendPort}`;
  let url;
  try {
    url = new URL(raw);
  } catch {
    fail("RSCTF_DEV_PUBLIC_URL must be an absolute HTTP(S) origin");
  }
  if (
    !["http:", "https:"].includes(url.protocol) ||
    url.username ||
    url.password ||
    url.pathname !== "/" ||
    url.search ||
    url.hash
  ) {
    fail(
      "RSCTF_DEV_PUBLIC_URL must be an HTTP(S) origin without credentials, path, query, or fragment",
    );
  }
  return url.origin;
}

export function developmentWorkers(environment, publicUrl, interfaces = networkInterfaces()) {
  const enabled = environment.RSCTF_WORKER_ALLOW_HTTP;
  const url = new URL(publicUrl);
  const aliases = environment.RSCTF_NETWORK_IPS?.trim() ? environment.RSCTF_NETWORK_IPS.split(",").map(ip => ip.trim()) : [];
  const local = ip => Object.values(interfaces).some(addresses => addresses?.some(entry => entry.address === ip));
  if (aliases.length > 16 || new Set(aliases).size !== aliases.length || aliases.some(ip =>
    environment.RSCTF_DEV_RUNTIME !== "docker" || !local(ip) || ip === url.hostname ||
    !trustedWorkerOrigin(`http://${ip}`, "10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10")
  )) {
    fail("RSCTF_NETWORK_IPS requires up to 16 distinct additional private interfaces in Docker mode");
  }
  const network = aliases.length ? { RSCTF_NETWORK_IPS: aliases.join(",") } : {};
  if (enabled === undefined || enabled === "false") return network;
  if (enabled !== "true") throw new Error("RSCTF_WORKER_ALLOW_HTTP must be true or false");
  const cidrs = environment.RSCTF_WORKER_TRUSTED_CIDRS?.split(",")
    .map((block) => block.trim()).join(",");
  const ip = url.hostname;
  const endpoint = environment.RSCTF_WORKER_PUBLIC_ENDPOINT;
  const port = Number(endpoint?.split(":")[1]);
  if (
    !trustedWorkerOrigin(publicUrl, cidrs) ||
    !local(ip) || aliases.some(address => !trustedWorkerOrigin(`http://${address}`, cidrs)) ||
    !Number.isInteger(port) || port < 1 || port > 65535 ||
    port === Number(url.port || 80) || endpoint !== `${ip}:${port}`
  ) {
    throw new Error(
      "Private worker enrollment requires a local HTTP origin within RSCTF_WORKER_TRUSTED_CIDRS and RSCTF_WORKER_PUBLIC_ENDPOINT on that IP with a distinct port",
    );
  }
  const pki = join(homedir(), ".config", "rsctf-dev", "worker-pki");
  return {
    ...network,
    RSCTF_WORKER_ALLOW_HTTP: "true",
    RSCTF_WORKER_TRUSTED_CIDRS: cidrs,
    RSCTF_WORKER_LISTEN: endpoint,
    RSCTF_WORKER_PUBLIC_ENDPOINT: endpoint,
    RSCTF_WORKER_SERVER_NAME: ip,
    RSCTF_WORKER_CA_CERT: join(pki, "worker-ca.crt"),
    RSCTF_WORKER_CA_KEY: join(pki, "worker-ca.key"),
    RSCTF_WORKER_SERVER_CERT: join(pki, "worker-server.crt"),
    RSCTF_WORKER_SERVER_KEY: join(pki, "worker-server.key"),
  };
}

function developmentVpn(environment, publicUrl, secrets) {
  const host = new URL(publicUrl).hostname;
  const ip = environment.RSCTF_DEV_VPN_BIND_IP ?? (host === "localhost" ? "127.0.0.1" : host);
  const privateNetworks = "10.0.0.0/8,172.16.0.0/12,192.168.0.0/16,100.64.0.0/10";
  if (ip !== "127.0.0.1" && (isIP(ip) !== 4 || !trustedWorkerOrigin(`http://${ip}`, privateNetworks))) {
    fail("Set RSCTF_DEV_VPN_BIND_IP to one local private IPv4 address for player WireGuard");
  }
  // Match compose.dev.yml and leave the standard WireGuard port for the host.
  const port = parseDevelopmentPort("RSCTF_DEV_VPN_PORT", environment.RSCTF_DEV_VPN_PORT, 51821);
  return {
    RSCTF_AD_VPN_SERVER_ENDPOINT: `${ip}:${port}`,
    RSCTF_AD_VPN_LISTEN_PORT: String(port),
    RSCTF_EVENT_VPN_CREDENTIAL_KEY: secrets.eventVpnCredentialKey,
  };
}

// Opt in as a set. Never pass the host's general Git config or SSH directory.
const devGitFiles = {
  RSCTF_DEV_GIT_CONFIG: "/etc/gitconfig",
  RSCTF_DEV_GIT_IDENTITY: "/run/rsctf-git/identity",
  RSCTF_DEV_GIT_KNOWN_HOSTS: "/run/rsctf-git/known_hosts",
};

export function developmentBackendEnvironment({
  environment = process.env,
  ports = developmentPorts(environment),
  secrets,
  directory = stateDirectory,
} = {}) {
  // Pair the scheduler with a real runtime. The preview role cannot provision
  // containers, and ambient production role/backend settings must stay ignored.
  const runtime = environment.RSCTF_DEV_RUNTIME ?? "preview";
  if (runtime !== "preview" && runtime !== "docker") {
    fail("RSCTF_DEV_RUNTIME must be preview or docker");
  }
  const resolvedSecrets = secrets ?? loadOrCreateDevelopmentSecrets(directory);
  const publicUrl = canonicalDevelopmentOrigin(
    environment.RSCTF_DEV_PUBLIC_URL,
    ports.frontend,
  );
  const files = join(directory, "files");
  mkdirSync(files, { recursive: true, mode: 0o700 });
  const relay = environment.RSCTF_DEV_HONEYPOT_PROXY_IP;
  if (relay && (!isIP(relay) || developmentFrontendHost(environment) !== "127.0.0.1")) {
    fail("Honeypot relay mode requires a single proxy IP and a loopback Vite listener");
  }
  return {
    ...sanitizedBaseEnvironment(environment),
    ...developmentWorkers(environment, publicUrl),
    CARGO_TERM_COLOR: "always",
    RUST_BACKTRACE: "1",
    RUST_LOG: environment.RSCTF_DEV_RUST_LOG || "rsctf=debug,tower_http=debug",
    RSCTF_ROLE: runtime === "docker" ? "all" : "development",
    ...(environment.RSCTF_DEV_ALLOW_COMPETITION_HISTORY_PURGE === "true"
      ? { RSCTF_ALLOW_COMPETITION_HISTORY_PURGE: "true" }
      : {}),
    ...(runtime === "docker"
      ? Object.fromEntries(Object.keys(devGitFiles).filter(key => environment[key]).map(key => [key, environment[key]]))
      : {}),
    ...(runtime === "docker" && environment.RSCTF_DEV_PLAYTEST_SCOPE
      ? { RSCTF_DEV_PLAYTEST_SCOPE: environment.RSCTF_DEV_PLAYTEST_SCOPE }
      : {}),
    RSCTF_BIND: `127.0.0.1:${ports.backend}`,
    RSCTF_DATABASE_URL: `postgres://rsctf_dev:rsctf_dev@127.0.0.1:${ports.postgres}/rsctf_dev`,
    RSCTF_REDIS_URL: `redis://127.0.0.1:${ports.redis}`,
    // The combined role reserves connections for scheduled work and VPN ownership.
    RSCTF_DB_MAX_CONNECTIONS: runtime === "docker" ? "35" : "29",
    RSCTF_PROVISIONING_CONCURRENCY: "4",
    RSCTF_REPO_SCAN_CONCURRENCY: "1",
    RSCTF_MIGRATE: "1",
    RSCTF_JWT_SECRET: resolvedSecrets.jwtSecret,
    RSCTF_IDENTITY_HASH_KEY: resolvedSecrets.identityHashKey,
    RSCTF_BOOTSTRAP_TOKEN: resolvedSecrets.bootstrapToken,
    RSCTF_PUBLIC_URL: publicUrl,
    RSCTF_COOKIE_SECURE: publicUrl.startsWith("https://") ? "true" : "false",
    RSCTF_TRUSTED_PROXY_CIDRS: "",
    // Vite always proxies the request. An empty value means its upstream
    // did not supply a trusted address, so never present Vite as the client.
    RSCTF_DEV_HONEYPOT_PROXY_IP: relay || "",
    RSCTF_STORAGE_ROOT: files,
    RSCTF_STATIC_DIR: join(directory, "no-static-build"),
    RSCTF_CONTAINER_BACKEND: runtime === "docker" ? "docker" : "none",
    ...(runtime === "docker" && {
      ...developmentVpn(environment, publicUrl, resolvedSecrets),
      // Keep managed services off the default installation's bridge.
      RSCTF_AD_VPN_SERVICES_NETWORK: "rsctf-source-dev-ad",
      RSCTF_AD_VPN_SERVICES_CIDR: environment.RSCTF_DEV_AD_CIDR || "10.13.41.0/24",
    }),
    RSCTF_TRAFFIC_CAPTURE_ENABLED: "false",
    RSCTF_AD_VPN_ENABLED: String(runtime === "docker"),
    RSCTF_AD_VPN_REQUIRED: String(runtime === "docker"),
    RSCTF_DISTRIBUTED_RATELIMIT: "false",
    RSCTF_EMAIL_CONFIRM: "false",
    RSCTF_ADMIN_CONFIRM: "false",
    RSCTF_ACTIVE_ON_REGISTER: "true",
    RSCTF_USE_CAPTCHA: "false",
  };
}

// Record the settings used by this runner. An interactive process has health
// checks but no supervisor to provide logs or restarts.
export function developmentManifest(environment, ports, host, publicUrl, workers, gateway) {
  const dependency = (service) => ({
    provider: "compose",
    project: projectName,
    service,
    ...(environment.DOCKER_HOST && { dockerHost: environment.DOCKER_HOST }),
  });
  const unit = environment.RSCTF_DEV_SYSTEMD_UNIT;
  const services = {
    ...(unit && { app: {
      provider: "systemd",
      scope: environment.RSCTF_DEV_SYSTEMD_SCOPE || "user",
      unit,
      restart: true,
    }}),
    api: { provider: "health", host: "127.0.0.1", port: ports.backend },
    frontend: { provider: "health", host, port: ports.frontend },
    postgres: dependency("db"),
    redis: dependency("redis"),
    ...(gateway && { gateway: dependency("source-dev-gateway") }),
  };
  const url = new URL(publicUrl);
  if (url.protocol === "http:" && isIP(url.hostname) === 4 &&
      (url.hostname !== host || Number(url.port || 80) !== ports.frontend)) {
    services.http = { provider: "health", host: url.hostname, port: Number(url.port || 80) };
  }
  if (workers.RSCTF_WORKER_LISTEN) {
    const [address, port] = workers.RSCTF_WORKER_LISTEN.split(":");
    services.worker = { provider: "listener", host: address, port: Number(port) };
  }
  workers.RSCTF_NETWORK_IPS?.split(",").forEach((ip, index) => {
    if (url.protocol === "http:") {
      services[`http-${index + 1}`] = { provider: "health", host: ip, port: Number(url.port || 80) };
    }
    if (services.worker) services[`worker-${index + 1}`] = { ...services.worker, host: ip };
  });
  return {
    schemaVersion: 1,
    name: "source-development",
    generatedBy: "development",
    ...(unit && { defaultService: "app" }),
    services,
  };
}

function recordDevelopment(ports, host, publicUrl, workers, gateway, required = false) {
  const document = developmentManifest(process.env, ports, host, publicUrl, workers, gateway);
  const result = spawnSync("python3", [join(repositoryRoot, "scripts", "rsctf_services.py")], {
    cwd: repositoryRoot,
    input: JSON.stringify(document),
    stdio: ["pipe", "inherit", "inherit"],
  });
  if (result.error || result.status !== 0) {
    const message = "Could not record CLI settings. Check Python 3.9+, the local Docker socket and systemd unit.";
    if (required) fail(message);
    log(message);
  }
}

function composeArguments(command, publicGateway = false) {
  const args = [
    "compose",
    "--project-name",
    projectName,
    "--file",
    composeFile,
  ];
  if (publicGateway) args.push("--file", publicComposeFile);
  return [...args, ...command];
}

function composeEnvironment(ports, frontendHost = "127.0.0.1", publicUrl) {
  const publicOrigin = new URL(
    publicUrl || `http://localhost:${ports.frontend}`,
  );
  return {
    ...process.env,
    RSCTF_DEV_DB_PORT: String(ports.postgres),
    RSCTF_DEV_REDIS_PORT: String(ports.redis),
    RSCTF_DEV_FRONTEND_PORT: String(ports.frontend),
    RSCTF_DEV_FRONTEND_HOST: frontendHost,
    RSCTF_DEV_DOMAIN: publicOrigin.hostname,
  };
}

function runChecked(command, args, options = {}) {
  const result = spawnSync(command, args, {
    cwd: options.cwd ?? repositoryRoot,
    env: options.env ?? process.env,
    stdio: options.stdio ?? "inherit",
  });
  if (result.error) throw result.error;
  if (result.status !== 0) {
    fail(`${command} exited with status ${result.status ?? "unknown"}`);
  }
}

function sharedCargoTargetDirectory() {
  const result = spawnSync(
    "git",
    ["rev-parse", "--path-format=absolute", "--git-common-dir"],
    { cwd: repositoryRoot, encoding: "utf8" },
  );
  if (result.error) throw result.error;
  if (result.status !== 0 || !result.stdout.trim()) {
    fail("git could not resolve the shared build directory");
  }
  return join(result.stdout.trim(), "rsctf-target");
}

function checkTool(command, args) {
  const result = spawnSync(command, args, { stdio: "ignore" });
  if (result.error || result.status !== 0) {
    fail(`${command} is required and must be available on PATH`);
  }
}

function startDependencies(ports, frontendHost, publicUrl, publicGateway) {
  const environment = composeEnvironment(ports, frontendHost, publicUrl);
  runChecked("docker", composeArguments(["config", "--quiet"], publicGateway), {
    env: environment,
  });
  runChecked(
    "docker",
    composeArguments(
      ["up", "--detach", "--wait", "--wait-timeout", "120"],
      publicGateway,
    ),
    { env: environment },
  );
}

function childIsRunning(child) {
  return child && child.exitCode === null && child.signalCode === null;
}

function signalChildGroup(child, signal) {
  if (
    !childIsRunning(child) ||
    !Number.isSafeInteger(child.pid) ||
    child.pid <= 0
  )
    return;
  try {
    if (process.platform === "win32") child.kill(signal);
    else process.kill(-child.pid, signal);
  } catch (error) {
    if (error?.code !== "ESRCH") throw error;
  }
}

function waitForChild(child) {
  if (!childIsRunning(child)) return Promise.resolve();
  return new Promise((resolvePromise) => child.once("close", resolvePromise));
}

async function stopChild(child, label) {
  if (!childIsRunning(child)) return;
  log(`stopping ${label}`);
  const closed = waitForChild(child);
  signalChildGroup(child, "SIGTERM");
  const graceful = await Promise.race([
    closed.then(() => true),
    new Promise((resolvePromise) =>
      setTimeout(() => resolvePromise(false), 5_000),
    ),
  ]);
  if (!graceful) {
    signalChildGroup(child, "SIGKILL");
    await closed;
  }
}

function buildBackend(environment, targetDirectory) {
  log("building Rust backend through the shared bounded compiler");
  runChecked(
    join(repositoryRoot, "scripts", "bounded-cargo.sh"),
    ["build", "--locked", "--bin", "rsctf"],
    {
      env: {
        ...environment,
        RSCTF_CARGO_TARGET_DIR: targetDirectory,
      },
    },
  );
}

// Run the checker firewall in a private network namespace. Never grant
// network administration to the host-side development process.
function developmentDockerSocket(environment) {
  const socket = environment.DOCKER_HOST || "unix:///var/run/docker.sock";
  if (!/^unix:\/\/\/[^,\n]+$/.test(socket) || environment.DOCKER_CONTEXT) {
    fail("Live development requires a local Docker Unix socket and no DOCKER_CONTEXT");
  }
  return socket.slice("unix://".length);
}

export function developmentDockerCommand(environment, binaryDirectory, rootless = false) {
  const socket = developmentDockerSocket(environment);
  const files = environment.RSCTF_STORAGE_ROOT;
  const args = [
    "run", "--rm", "--init", "--name", backendContainerName,
    "--cap-add", "NET_ADMIN", "--security-opt", "no-new-privileges:true",
    "--network", `${projectName}_default`,
    "--network", environment.RSCTF_AD_VPN_SERVICES_NETWORK,
    "--publish", `${environment.RSCTF_BIND}:8080`,
    "--sysctl", "net.ipv4.ip_forward=1",
    "--publish", `${environment.RSCTF_AD_VPN_SERVER_ENDPOINT}:${environment.RSCTF_AD_VPN_LISTEN_PORT}/udp`,
    "--mount", `type=bind,src=${join(binaryDirectory, "rsctf")},dst=/opt/rsctf-debug/rsctf,readonly`,
    "--mount", `type=bind,src=${socket},dst=/var/run/docker.sock`,
    "--mount", `type=bind,src=${files},dst=${files}`,
  ];
  const env = {
    ...environment,
    RSCTF_BIND: "0.0.0.0:8080",
    RSCTF_DATABASE_URL: "postgres://rsctf_dev:rsctf_dev@db:5432/rsctf_dev",
    RSCTF_REDIS_URL: "redis://redis:6379",
  };
  if (Object.keys(devGitFiles).some(key => environment[key])) {
    for (const [key, destination] of Object.entries(devGitFiles)) {
      const source = environment[key];
      if (!source || !isAbsolute(source) || /[,\r\n"]/.test(source) ||
          !lstatSync(source, { throwIfNoEntry: false })?.isFile()) {
        fail(`${key} must name an absolute regular file for development Git access`);
      }
      args.push("--mount", `type=bind,src=${source},dst=${destination},readonly`);
      delete env[key];
    }
  }
  if (environment.RSCTF_WORKER_LISTEN) {
    const port = environment.RSCTF_WORKER_LISTEN.split(":")[1];
    const pki = dirname(environment.RSCTF_WORKER_CA_CERT);
    args.push("--publish", `${environment.RSCTF_WORKER_LISTEN}:${port}`,
      "--mount", `type=bind,src=${pki},dst=${pki},readonly`);
    env.RSCTF_WORKER_LISTEN = `0.0.0.0:${port}`;
  }
  const forwards = [];
  for (const host of environment.RSCTF_NETWORK_IPS?.split(",") ?? []) {
    for (const [primary, proto] of [[environment.RSCTF_WORKER_LISTEN, "tcp"], [environment.RSCTF_AD_VPN_SERVER_ENDPOINT, "udp"]]) {
      if (!primary) continue;
      const [address, port] = primary.split(":");
      if (address === host) continue;
      if (rootless) forwards.push({ address, host, port: Number(port), proto: proto + "4" });
      else args.push("--publish", `${host}:${port}:${port}${proto === "udp" ? "/udp" : ""}`);
    }
  }
  // Docker reads values from the sanitized child environment, never argv.
  for (const key of Object.keys(env)) {
    if (key.startsWith("RSCTF_") || key === "RUST_LOG" || key === "RUST_BACKTRACE") {
      args.push("--env", key);
    }
  }
  // A private host umask can make the linked binary owner-only. The startup
  // probe re-executes it as a checker UID, so install a container-local copy.
  args.push("--entrypoint", "/bin/sh", runtimeImage, "-ec",
    "install -m 0555 /opt/rsctf-debug/rsctf /usr/local/bin/rsctf && exec /usr/local/bin/rsctf");
  return { args, env, forwards };
}

// Rootless Docker binds a single internal loopback port even for distinct
// parent IPs. Share that binding only after the app owns the primary mapping.
export function publishRootlessAliases(environment, forwards, run = spawnSync) {
  const socket = join(environment.XDG_RUNTIME_DIR, "dockerd-rootless", "api.sock");
  const control = (...args) => {
    const result = run("rootlessctl", [`--socket=${socket}`, ...args], {
      env: environment, encoding: "utf8", timeout: 5000,
    });
    if (result.status !== 0) fail(`RootlessKit ${args[0]} failed. Check ${socket} and port availability`);
    return result.stdout.trim();
  };
  const list = () => control("list-ports", "--json").split("\n").filter(Boolean).map(line => JSON.parse(line));
  const existing = list();
  const owned = [];
  const close = () => {
    if (!owned.length) return;
    const current = list();
    for (const { id, spec } of owned.splice(0)) {
      if (current.some(entry => entry.id === id && JSON.stringify(entry.spec) === JSON.stringify(spec))) {
        control("remove-ports", String(id));
      }
    }
  };
  try {
    for (const { address, host, port, proto } of forwards) {
      if (!existing.some(({ spec }) => spec.parentIP === address && spec.parentPort === port &&
          spec.childIP === "127.0.0.1" && spec.childPort === port && spec.proto === proto)) {
        fail(`Missing primary RootlessKit mapping for ${address}:${port}/${proto}`);
      }
      owned.push(JSON.parse(control("add-ports", "--json", `${host}:${port}:${port}/${proto}`)));
    }
    return close;
  } catch (error) {
    close();
    throw error;
  }
}

// A preview started with umask 0077 leaves owner-only ancestors above the
// published checker revisions. The private state directory stays 0700 on
// the host. Inside Docker only the files subtree is mounted. Traverse only
// the fixed checkers/<game>/<slug>/revisions hierarchy, never its contents.
export function prepareCheckerDirectories(directory) {
  const parent = lstatSync(directory);
  if (!parent.isDirectory() || (parent.mode & 0o077) !== 0) {
    fail("Docker development needs a private .rsctf-dev directory (mode 0700)");
  }
  function visit(path, depth) {
    const stat = lstatSync(path, { throwIfNoEntry: false });
    if (!stat?.isDirectory()) return;
    if ((stat.mode & 0o777) === 0o700) chmodSync(path, 0o711);
    if (depth === 0) visit(join(path, "checkers"), 1);
    else if (depth === 3) visit(join(path, "revisions"), 4);
    else if (depth < 3) {
      for (const entry of readdirSync(path, { withFileTypes: true })) {
        if (entry.isDirectory() && (depth !== 1 || /^\d+$/.test(entry.name))) {
          visit(join(path, entry.name), depth + 1);
        }
      }
    }
  }
  visit(join(directory, "files"), 0);
}

function prepareDevelopmentDocker(environment) {
  const python = process.env.RSCTF_DEV_CHECKER_PYTHON ?? "3.12";
  if (python !== "3.12" && python !== "3.14") {
    fail("RSCTF_DEV_CHECKER_PYTHON must be 3.12 or 3.14");
  }
  const base = python === "3.14"
    ? ["--build-arg", "DEV_BASE=ubuntu:26.04@sha256:a8417def3fc37c2d8cf513fe69ef871d415a45a27847779fae461c5047710edd"]
    : [];
  prepareCheckerDirectories(stateDirectory);
  const network = environment.RSCTF_AD_VPN_SERVICES_NETWORK;
  const inspected = spawnSync("docker", ["network", "inspect", network], { stdio: "ignore", env: environment });
  if (inspected.status !== 0) {
    runChecked("docker", ["network", "create", "--internal", "--subnet",
      environment.RSCTF_AD_VPN_SERVICES_CIDR, network], { env: environment });
  }
  runChecked("docker", ["build", ...base, "--tag", runtimeImage, "--file",
    "deploy/Dockerfile.development-runtime", "deploy"], { env: environment });
}

// docker run can exit before the daemon finishes --rm. Never delete a
// container by name here: another development session may own it.
export async function waitForBackendRemoval(environment, run = spawnSync, timeoutMs = 30_000) {
  if (environment.RSCTF_CONTAINER_BACKEND !== "docker") return;
  const deadline = Date.now() + timeoutMs;
  for (;;) {
    const result = run("docker", [
      "container", "ls", "--all", "--quiet", "--filter", `name=^/${backendContainerName}$`,
    ], { env: environment, encoding: "utf8", timeout: 3_000 });
    if (result.status !== 0 || result.error) fail("cannot check development container removal");
    if (!result.stdout.trim()) return;
    if (Date.now() >= deadline) fail(`timed out waiting for ${backendContainerName} to be removed`);
    await new Promise((resolvePromise) => setTimeout(resolvePromise, 250));
  }
}

function spawnBackend(environment, targetDirectory) {
  log("starting Rust backend (automatic bounded rebuild is enabled)");
  const executable = join(
    targetDirectory,
    "debug",
    process.platform === "win32" ? "rsctf.exe" : "rsctf",
  );
  if (!existsSync(executable)) {
    fail(`bounded backend build did not produce ${executable}`);
  }
  const rootless = environment.RSCTF_NETWORK_IPS && spawnSync("docker", ["info", "--format", "{{json .SecurityOptions}}"], {
    env: environment, encoding: "utf8", timeout: 10000,
  }).stdout?.includes("name=rootless");
  const docker = environment.RSCTF_CONTAINER_BACKEND === "docker"
    ? developmentDockerCommand(environment, dirname(executable), rootless)
    : undefined;
  const child = spawn(docker ? "docker" : executable, docker?.args ?? [], {
    cwd: repositoryRoot,
    env: docker?.env ?? environment,
    stdio: "inherit",
    detached: process.platform !== "win32",
  });
  if (docker?.forwards.length) {
    void waitForExactResponse(`http://${environment.RSCTF_BIND}/healthz`, "ok", 120000, () => !childIsRunning(child))
      .then(ready => {
        if (!childIsRunning(child)) return;
        if (!ready) fail("Timed out waiting for the backend before publishing additional ports");
        const close = publishRootlessAliases(environment, docker.forwards);
        child.once("close", () => {
          try { close(); } catch (error) { log(error.message); }
        });
        log("additional RootlessKit ports are ready");
      }).catch(error => log(`additional ports unavailable: ${error.message}`));
  }
  return child;
}

function spawnFrontend(environment, ports, frontendHost) {
  const digest = (suffix) => createHash("sha256")
    .update(readFileSync(join(repositoryRoot, "scripts", `bootstrap-worker.${suffix}`)))
    .digest("hex");
  log("starting Vite frontend with hot module replacement");
  return spawn(
    "pnpm",
    [
      "exec",
      "vite",
      "--host",
      frontendHost,
      "--port",
      String(ports.frontend),
      "--strictPort",
    ],
    {
      cwd: join(repositoryRoot, "web"),
      env: {
        ...sanitizedBaseEnvironment(environment),
        ...(environment.RSCTF_WORKER_ALLOW_HTTP === "true" && {
          VITE_DEV_WORKER_ORIGIN: environment.RSCTF_PUBLIC_URL,
          VITE_DEV_WORKER_ORIGINS: (environment.RSCTF_NETWORK_IPS?.split(",") ?? []).map(ip => {
            const url = new URL(environment.RSCTF_PUBLIC_URL);
            url.hostname = ip;
            return url.origin;
          }).join(","),
          VITE_DEV_WORKER_CIDRS: environment.RSCTF_WORKER_TRUSTED_CIDRS,
          VITE_DEV_WORKER_ENDPOINT: environment.RSCTF_WORKER_PUBLIC_ENDPOINT,
          VITE_DEV_WORKER_LINUX_SHA256: digest("sh"),
          VITE_DEV_WORKER_WINDOWS_SHA256: digest("ps1"),
        }),
        FORCE_COLOR: "1",
        VITE_BACKEND_URL: `http://127.0.0.1:${ports.backend}`,
        VITE_APP_GIT_NAME: "source-development",
        VITE_APP_GIT_SHA: "working-tree",
        VITE_APP_BUILD_TIMESTAMP: new Date().toISOString(),
      },
      stdio: "inherit",
      detached: process.platform !== "win32",
    },
  );
}

function backendWatchers(onChange) {
  const watchers = [];
  const watchDirectory = (path) => {
    if (!existsSync(path)) return;
    watchers.push(
      watch(path, { recursive: true, encoding: "utf8" }, (_event, filename) => {
        if (!filename || /(?:^|\/)(?:target|\.git)(?:\/|$)/.test(filename))
          return;
        if (/\.(?:rs|sql)$/.test(filename)) onChange(filename);
      }),
    );
  };
  const watchFile = (path) => {
    if (!existsSync(path)) return;
    watchers.push(watch(path, () => onChange(path)));
  };
  watchDirectory(join(repositoryRoot, "src"));
  watchDirectory(join(repositoryRoot, "lib", "worker-protocol"));
  watchFile(join(repositoryRoot, "Cargo.toml"));
  watchFile(join(repositoryRoot, "Cargo.lock"));
  watchFile(join(repositoryRoot, "build.rs"));
  return watchers;
}

async function waitForExactResponse(
  url,
  expected,
  timeoutMilliseconds,
  shouldStop = () => false,
) {
  const deadline = Date.now() + timeoutMilliseconds;
  while (Date.now() < deadline && !shouldStop()) {
    try {
      const response = await fetch(url, { signal: AbortSignal.timeout(1_000) });
      if (response.ok && (await response.text()) === expected) return true;
    } catch {
      // Compilation and process restarts make temporary connection failures expected.
    }
    await new Promise((resolvePromise) => setTimeout(resolvePromise, 500));
  }
  return false;
}

function help() {
  process.stdout.write(`Usage: node scripts/dev.mjs [option]\n\n`);
  process.stdout.write(
    `  (no option)   Start isolated dependencies, Rust auto-reload, and Vite HMR\n`,
  );
  process.stdout.write(
    `  --public      Start the same source stack with its trusted HTTPS gateway\n`,
  );
  process.stdout.write(
    `  --deps-only   Start only the isolated PostgreSQL and Redis containers\n`,
  );
  process.stdout.write(`  --status      Show development dependency status\n`);
  process.stdout.write(`  --write-manifest  Record CLI settings without starting or stopping services\n`);
  process.stdout.write(
    `  --down        Stop development dependencies while preserving their volumes\n`,
  );
  process.stdout.write(
    `  --token       Print the local first-admin bootstrap token\n`,
  );
  process.stdout.write(`  --help        Show this help\n`);
  process.stdout.write(
    `\nRSCTF_DEV_RUNTIME=preview (default) or docker (starts event scheduling, checkers and containers)\n`,
  );
}

async function runDevelopment() {
  const option = process.argv[2];
  if (process.argv.length > 3) fail("only one option is accepted; use --help");
  if (option === "--help") {
    help();
    return;
  }

  const ports = developmentPorts();
  if (option === "--token") {
    process.stdout.write(
      `${loadOrCreateDevelopmentSecrets().bootstrapToken}\n`,
    );
    return;
  }

  if (option === "--write-manifest") {
    const url = canonicalDevelopmentOrigin(process.env.RSCTF_DEV_PUBLIC_URL, ports.frontend);
    recordDevelopment(ports, developmentFrontendHost(), url, developmentWorkers(process.env, url), false, true);
    return;
  }
  checkTool("docker", ["compose", "version"]);
  if (option === "--status") {
    runChecked("docker", composeArguments(["ps"], true), {
      env: composeEnvironment(ports),
    });
    return;
  }
  if (option === "--down") {
    runChecked("docker", composeArguments(["down", "--remove-orphans"], true), {
      env: composeEnvironment(ports),
    });
    log("development dependencies stopped; database and files are preserved");
    return;
  }

  const secrets = loadOrCreateDevelopmentSecrets();
  if (option && option !== "--deps-only" && option !== "--public")
    fail(`unknown option ${option}; use --help`);

  const publicGateway = option === "--public";
  const frontendHost = developmentFrontendHost();
  const publicUrl = canonicalDevelopmentOrigin(
    process.env.RSCTF_DEV_PUBLIC_URL,
    ports.frontend,
  );
  if (
    publicGateway &&
    (frontendHost.startsWith("127.") || !publicUrl.startsWith("https://"))
  ) {
    fail(
      "--public requires an HTTPS RSCTF_DEV_PUBLIC_URL and a non-loopback RSCTF_DEV_FRONTEND_HOST",
    );
  }

  if (process.env.RSCTF_DEV_RUNTIME === "docker") developmentDockerSocket(process.env);
  startDependencies(ports, frontendHost, publicUrl, publicGateway);
  if (option === "--deps-only") {
    log(`PostgreSQL: 127.0.0.1:${ports.postgres}`);
    log(`Redis:      127.0.0.1:${ports.redis}`);
    return;
  }

  checkTool("cargo", ["--version"]);
  checkTool("pnpm", ["--version"]);
  if (
    !existsSync(join(repositoryRoot, "web", "node_modules", ".modules.yaml"))
  ) {
    log("installing locked frontend dependencies");
    runChecked("pnpm", ["install", "--frozen-lockfile"], {
      cwd: join(repositoryRoot, "web"),
    });
  }

  const backendEnvironment = developmentBackendEnvironment({ ports, secrets });
  log(backendEnvironment.RSCTF_ROLE === "all"
    ? `Docker runtime: scheduled rounds and containers start automatically. Player WireGuard required on ${backendEnvironment.RSCTF_AD_VPN_SERVER_ENDPOINT}/udp`
    : "Preview only: rounds and containers are disabled. Set RSCTF_DEV_RUNTIME=docker for live events.");
  recordDevelopment(ports, frontendHost, publicUrl, backendEnvironment, publicGateway);
  const cargoTargetDirectory = sharedCargoTargetDirectory();
  if (backendEnvironment.RSCTF_CONTAINER_BACKEND === "docker") {
    prepareDevelopmentDocker(backendEnvironment);
  }
  buildBackend(backendEnvironment, cargoTargetDirectory);
  await waitForBackendRemoval(backendEnvironment);
  let backend = spawnBackend(backendEnvironment, cargoTargetDirectory);
  let frontend = spawnFrontend(backendEnvironment, ports, frontendHost);
  let shuttingDown = false;
  let restartTimer;
  let restartQueue = Promise.resolve();
  const watchers = backendWatchers((path) => {
    if (shuttingDown) return;
    clearTimeout(restartTimer);
    restartTimer = setTimeout(() => {
      restartQueue = restartQueue.then(async () => {
        log(`backend source changed (${path}); rebuilding one local batch`);
        if (!shuttingDown) {
          try {
            buildBackend(backendEnvironment, cargoTargetDirectory);
          } catch (error) {
            log(
              `backend rebuild failed; the previous process remains live (${error?.message || error})`,
            );
            return;
          }
          await stopChild(backend, "Rust backend");
          try {
            await waitForBackendRemoval(backendEnvironment);
            if (!shuttingDown) backend = spawnBackend(backendEnvironment, cargoTargetDirectory);
          } catch (error) {
            log(`backend restart failed (${error?.message || error}); retry on the next Rust change`);
          }
        }
      });
    }, 1_000);
  });

  const shutdown = async (signal, exitCode = 0) => {
    if (shuttingDown) return;
    shuttingDown = true;
    clearTimeout(restartTimer);
    log(`received ${signal}; stopping source processes`);
    for (const watcher of watchers) watcher.close();
    await Promise.all([
      stopChild(frontend, "Vite frontend"),
      stopChild(backend, "Rust backend"),
    ]);
    log(
      "PostgreSQL and Redis remain available for the next run; use --down to stop them",
    );
    process.exitCode = exitCode;
  };

  process.once("SIGINT", () => void shutdown("SIGINT"));
  process.once("SIGTERM", () => void shutdown("SIGTERM"));
  frontend.once("close", (code, signal) => {
    if (!shuttingDown) {
      log(
        `Vite exited unexpectedly (${signal || code}); stopping the development session`,
      );
      void shutdown("Vite exit", code || 1);
    }
  });
  backend.on("close", (code, signal) => {
    if (!shuttingDown && backend.exitCode !== null) {
      log(
        `backend stopped (${signal || code}); it will restart after the next Rust change`,
      );
    }
  });

  log(`browser URL: ${publicUrl}`);
  log(`first-admin bootstrap token: ${secrets.bootstrapToken}`);
  log(
    "remote host: forward the frontend port over SSH instead of exposing Vite publicly",
  );
  const ready = await waitForExactResponse(
    `http://127.0.0.1:${ports.backend}/healthz`,
    "ok",
    20 * 60 * 1_000,
    () => shuttingDown,
  );
  if (!shuttingDown) {
    if (ready)
      log(
        "backend is healthy; edit web/src for instant HMR or src for automatic rebuild",
      );
    else
      log(
        "backend did not become healthy within 20 minutes; inspect the Rust output above",
      );
  }
}

if (
  process.argv[1] &&
  resolve(process.argv[1]) === fileURLToPath(import.meta.url)
) {
  runDevelopment().catch((error) => {
    process.stderr.write(`${error?.stack || error}\n`);
    process.exitCode = 1;
  });
}
