import { trustedWorkerOrigin } from './workerNetwork.mjs'

const workerInstallOrigin = (origin: string): string => {
  const parsed = new URL(origin)
  const loopbackHttp =
    parsed.protocol === 'http:' && (parsed.hostname === 'localhost' || parsed.hostname === '127.0.0.1')
  if (
    (!loopbackHttp && parsed.protocol !== 'https:') ||
    parsed.username ||
    parsed.password ||
    parsed.origin !== origin
  ) {
    throw new Error('worker installation requires one exact HTTPS or loopback HTTP origin')
  }
  if (!/^[A-Za-z0-9.-]+(?::[0-9]{1,5})?$/.test(parsed.host)) {
    throw new Error('worker installation origin is not shell-safe')
  }
  return parsed.origin
}

const workerUnixCommand = (origin: string, arguments_: string): string => {
  const safeOrigin = workerInstallOrigin(origin)
  return `(t=$(mktemp) || exit 1; trap 'rm -f "$t"' 0 HUP INT TERM; wget -q -T 30 -O "$t" ${safeOrigin}/install/worker && sh "$t" ${arguments_})`
}

export const workerInstallCommand = (origin: string): string => {
  const safeOrigin = workerInstallOrigin(origin)
  return workerUnixCommand(safeOrigin, `--server-url ${safeOrigin}`)
}

export const workerWindowsInstallCommand = (origin: string): string => {
  const safeOrigin = workerInstallOrigin(origin)
  return `& ([scriptblock]::Create((Invoke-RestMethod ${safeOrigin}/install/worker.ps1))) -ServerUrl ${safeOrigin}`
}

export const workerUninstallCommand = (origin: string): string => {
  return workerUnixCommand(origin, '--uninstall')
}

export const workerWindowsUninstallCommand = (origin: string): string => {
  const safeOrigin = workerInstallOrigin(origin)
  return `& ([scriptblock]::Create((Invoke-RestMethod ${safeOrigin}/install/worker.ps1))) -Uninstall`
}

type DevelopmentWorkerInstall = {
  origin: string | undefined
  trustedCidrs: string | undefined
  linuxDigest: string | undefined
  windowsDigest: string | undefined
}

function privateWorkerCommands(origin: string, config: DevelopmentWorkerInstall) {
  const { linuxDigest, windowsDigest, trustedCidrs } = config
  const digest = /^[a-f0-9]{64}$/
  if (
    !trustedWorkerOrigin(origin, trustedCidrs) ||
    !linuxDigest ||
    !windowsDigest ||
    !digest.test(linuxDigest) ||
    !digest.test(windowsDigest)
  ) {
    return null
  }

  const linux = (args: string) =>
    `(t=$(mktemp) || exit 1; trap 'rm -f "$t"' 0 HUP INT TERM; curl -q -fsS --noproxy '*' --max-time 30 --max-filesize 262144 -o "$t" ${origin}/install/worker && printf '%s  %s\\n' ${linuxDigest} "$t" | sha256sum -c - && sh "$t" ${args})`
  const windows = (args: string) =>
    `& { $p = [IO.Path]::GetTempFileName(); try { curl.exe -q -fsS --noproxy '*' --max-time 30 --max-filesize 262144 -o $p ${origin}/install/worker.ps1; if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $p -Algorithm SHA256).Hash -ne '${windowsDigest}') { throw 'Worker installer verification failed' }; & ([scriptblock]::Create([IO.File]::ReadAllText($p))) ${args} } finally { Remove-Item -LiteralPath $p -Force } }`
  return {
    linux: linux(`--allow-http-from '${trustedCidrs}' --server-url ${origin}`),
    windows: windows(`-AllowHttpFrom '${trustedCidrs}' -ServerUrl ${origin}`),
    linuxUninstall: linux('--uninstall'),
    windowsUninstall: windows('-Uninstall'),
  }
}

/** Inventory and existing worker records remain usable without a trusted installer origin. */
export const workerInstallCommands = (origin: string, development?: DevelopmentWorkerInstall) => {
  try {
    if (development?.origin === origin) return privateWorkerCommands(origin, development)
    return {
      linux: workerInstallCommand(origin),
      windows: workerWindowsInstallCommand(origin),
      linuxUninstall: workerUninstallCommand(origin),
      windowsUninstall: workerWindowsUninstallCommand(origin),
    }
  } catch {
    return null
  }
}
