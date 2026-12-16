// Shared by the source runner and its Vite page. Only literal IPv4 origins
// can be used in private installer commands.
function ipv4(value) {
  const parts = value.split('.')
  if (parts.length !== 4 || parts.some(p => !/^(0|[1-9]\d{0,2})$/.test(p) || Number(p) > 255)) return null
  return parts.reduce((ip, part) => ip * 256 + Number(part), 0)
}

export function trustedWorkerOrigin(origin, cidrs) {
  if (!cidrs || !/^http:\/\/[\d.]+(?::[1-9]\d{0,4})?$/.test(origin)) return false
  let url
  try {
    url = new URL(origin)
  } catch {
    return false
  }
  const ip = ipv4(url.hostname)
  if (url.origin !== origin || ip === null) return false
  let trusted = false
  for (const block of cidrs.split(',')) {
    const match = /^([\d.]+)\/([1-9]|[12]\d|3[0-2])$/.exec(block)
    if (!match) return false
    const base = ipv4(match[1])
    const size = 2 ** (32 - Number(match[2]))
    if (base === null || base % size !== 0) return false
    const [a, b] = match[1].split('.').map(Number)
    const prefix = Number(match[2])
    if (
      !(a === 10 && prefix >= 8) &&
      !(a === 172 && b >= 16 && b <= 31 && prefix >= 12) &&
      !(a === 192 && b === 168 && prefix >= 16) &&
      !(a === 100 && b >= 64 && b <= 127 && prefix >= 10)
    ) return false
    if (ip >= base && ip < base + size) trusted = true
  }
  return trusted
}
