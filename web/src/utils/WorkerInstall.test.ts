import assert from 'node:assert/strict'
import test from 'node:test'
import {
  workerInstallCommand,
  workerInstallCommands,
  workerUninstallCommand,
  workerWindowsInstallCommand,
  workerWindowsUninstallCommand,
} from './WorkerInstall'

test('worker install command contains only the public HTTPS origin', () => {
  assert.equal(
    workerInstallCommand('https://tcp.1pc.tf'),
    `(t=$(mktemp) || exit 1; trap 'rm -f "$t"' 0 HUP INT TERM; wget -q -T 30 -O "$t" https://tcp.1pc.tf/install/worker && sh "$t" --server-url https://tcp.1pc.tf)`
  )
})

test('worker install command permits an exact loopback origin for source development', () => {
  assert.equal(
    workerInstallCommand('http://localhost:63000'),
    `(t=$(mktemp) || exit 1; trap 'rm -f "$t"' 0 HUP INT TERM; wget -q -T 30 -O "$t" http://localhost:63000/install/worker && sh "$t" --server-url http://localhost:63000)`
  )
})

test('Windows worker command contains only the public HTTPS origin', () => {
  assert.equal(
    workerWindowsInstallCommand('https://tcp.1pc.tf'),
    '& ([scriptblock]::Create((Invoke-RestMethod https://tcp.1pc.tf/install/worker.ps1))) -ServerUrl https://tcp.1pc.tf'
  )
})

test('worker uninstall commands contain only the public HTTPS origin', () => {
  assert.equal(
    workerUninstallCommand('https://tcp.1pc.tf'),
    `(t=$(mktemp) || exit 1; trap 'rm -f "$t"' 0 HUP INT TERM; wget -q -T 30 -O "$t" https://tcp.1pc.tf/install/worker && sh "$t" --uninstall)`
  )
  assert.equal(
    workerWindowsUninstallCommand('https://tcp.1pc.tf'),
    '& ([scriptblock]::Create((Invoke-RestMethod https://tcp.1pc.tf/install/worker.ps1))) -Uninstall'
  )
})

test('worker inventory offers all commands on supported origins', () => {
  for (const origin of ['https://ctf.example.org', 'http://localhost:63000', 'http://127.0.0.1']) {
    assert.deepEqual(workerInstallCommands(origin), {
      linux: workerInstallCommand(origin),
      windows: workerWindowsInstallCommand(origin),
      linuxUninstall: workerUninstallCommand(origin),
      windowsUninstall: workerWindowsUninstallCommand(origin),
    })
  }
})

test('only the configured private origin offers checksum-verified private installers', () => {
  const origin = 'http://100.72.1.2'
  const config = { origin, trustedCidrs: '100.72.0.0/16', linuxDigest: 'a'.repeat(64), windowsDigest: 'b'.repeat(64) }
  const commands = workerInstallCommands(origin, config)
  assert.ok(commands)
  assert.match(commands.linux, /sha256sum -c - && sh .* --allow-http-from '100\.72\.0\.0\/16' --server-url http:\/\/100\.72\.1\.2/)
  assert.match(commands.windows, /Get-FileHash .* -AllowHttpFrom '100\.72\.0\.0\/16' -ServerUrl http:\/\/100\.72\.1\.2/)
  for (const command of Object.values(commands)) {
    assert.match(command, /--noproxy '\*'/)
    assert.doesNotMatch(command, /token/i)
    assert.ok(command.includes(command.startsWith('&') ? config.windowsDigest : config.linuxDigest))
  }
  assert.equal(workerInstallCommands(origin), null)
  assert.equal(workerInstallCommands('http://100.72.1.3', config), null)
  assert.equal(workerInstallCommands(origin, { ...config, linuxDigest: 'bad' }), null)
  assert.equal(workerInstallCommands(origin, { ...config, windowsDigest: undefined }), null)
  assert.equal(workerInstallCommands(origin + ':81', config), null)
  for (const trustedCidrs of [undefined, '', '100.72.2.0/24', '100.72.1.2/16', '100.72.0.0/16,0.0.0.0/0', "100.72.0.0/16';id"]) {
    assert.equal(workerInstallCommands(origin, { ...config, trustedCidrs }), null)
  }
  for (const invalid of ['http://100.128.0.1', 'http://100.63.0.1', origin + ':0', origin + '/path']) {
    assert.equal(workerInstallCommands(invalid, { ...config, origin: invalid }), null)
  }
})

test('private enrollment accepts configured HTTP ports and multiple private networks', () => {
  const trustedCidrs = '192.168.1.0/24,172.20.1.0/24,10.0.0.0/8'
  for (const host of ['192.168.1.9', '172.20.1.2', '10.1.2.3']) {
    const origin = `http://${host}:8090`
    const settings = { origin, trustedCidrs, linuxDigest: 'a'.repeat(64), windowsDigest: 'b'.repeat(64) }
    const commands = workerInstallCommands(origin, settings)
    assert.ok(commands?.linux.includes(`--allow-http-from '${trustedCidrs}' --server-url ${origin}`))
    assert.ok(commands?.windows.includes(`-AllowHttpFrom '${trustedCidrs}' -ServerUrl ${origin}`))
  }
})

test('unsupported origins leave inventory usable and never generate commands', () => {
  for (const origin of [
    'http://100.64.0.1',
    'http://192.168.1.20:63000',
    'null',
    'http://tcp.1pc.tf',
    'http://localhost.example',
    'https://user@tcp.1pc.tf',
    'https://tcp.1pc.tf/path',
    'https://tcp.1pc.tf;touch-pwned',
  ]) {
    assert.equal(workerInstallCommands(origin), null)
    assert.throws(() => workerInstallCommand(origin))
    assert.throws(() => workerWindowsInstallCommand(origin))
    assert.throws(() => workerUninstallCommand(origin))
    assert.throws(() => workerWindowsUninstallCommand(origin))
  }
})
