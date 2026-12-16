[CmdletBinding()]
param(
    [ValidatePattern('^https?://[A-Za-z0-9.-]+(?::[0-9]{1,5})?\z')]
    [string]$ServerUrl,

    [ValidatePattern('^v[0-9]+\.[0-9]+\.[0-9]+$')]
    [string]$Version,

    [switch]$Uninstall,
    [ValidatePattern('^[0-9.,/]+\z')]
    [string]$AllowHttpFrom
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
Set-StrictMode -Version Latest
Add-Type -AssemblyName System.Net.Http

$repository = 'dimasma0305/rsctf'
$releaseBase = "https://github.com/$repository/releases"
$temporaryDirectory = Join-Path ([System.IO.Path]::GetTempPath()) ("rsctf-worker-bootstrap-" + [Guid]::NewGuid().ToString('N'))
$installerPath = Join-Path $temporaryDirectory 'install-worker.ps1'
$checksumPath = Join-Path $temporaryDirectory 'SHA256SUMS'
$agentPath = Join-Path $env:ProgramFiles 'RSCTF Worker\rsctf-worker-agent.exe'
$stateDirectory = Join-Path $env:ProgramData 'RSCTF Worker'
$readyPath = Join-Path $stateDirectory 'connected'
$taskName = 'RSCTF Worker Agent'
$connectionTimeoutSeconds = 45
$identityNames = @('worker-key.pem', 'worker-cert.pem', 'worker-ca.pem', 'worker.json')

function ConvertTo-IPv4Number([string]$Address) {
    $parsed = [IPAddress]::Parse($Address)
    if ($parsed.AddressFamily -ne 'InterNetwork' -or $parsed.ToString() -cne $Address) {
        throw 'Expected a canonical IPv4 address'
    }
    [long]$number = 0
    foreach ($octet in $parsed.GetAddressBytes()) { $number = $number * 256 + $octet }
    return $number
}

function Assert-PrivateRoute {
    if ($ServerUrl -cnotmatch '^http://([0-9.]+)(?::[1-9][0-9]{0,4})?\z') {
        throw 'Expected a private HTTP IPv4 origin'
    }
    $address = $Matches[1]
    $server = ConvertTo-IPv4Number $address
    if (([Uri]$ServerUrl).Host -cne $address) { throw 'Invalid server address' }
    $route = Find-NetRoute -RemoteIPAddress $address | Where-Object { $_.PSObject.Properties['IPAddress'] }
    $source = ConvertTo-IPv4Number $route.IPAddress
    $fromAllowed = $false
    $toAllowed = $false
    foreach ($block in $AllowHttpFrom.Split(',')) {
        if ($block -notmatch '^([0-9.]+)/([1-9]|[12][0-9]|3[0-2])\z') { throw 'Invalid trusted CIDR' }
        $network = $Matches[1]
        $prefix = [int]$Matches[2]
        $base = ConvertTo-IPv4Number $network
        $size = [Math]::Pow(2, 32 - $prefix)
        $a, $b, $null = ([IPAddress]$network).GetAddressBytes()
        if ($base % $size -ne 0 -or -not (
            ($a -eq 10 -and $prefix -ge 8) -or
            ($a -eq 172 -and $b -ge 16 -and $b -le 31 -and $prefix -ge 12) -or
            ($a -eq 192 -and $b -eq 168 -and $prefix -ge 16) -or
            ($a -eq 100 -and $b -ge 64 -and $b -le 127 -and $prefix -ge 10)
        )) { throw 'Expected a private or shared IPv4 network' }
        if ($source -ge $base -and $source -lt $base + $size) { $fromAllowed = $true }
        if ($server -ge $base -and $server -lt $base + $size) { $toAllowed = $true }
    }
    if (-not ($fromAllowed -and $toAllowed)) {
        throw 'HTTP enrollment requires the server and route source in trusted private CIDRs'
    }
}

function Get-HttpsFile {
    param([string]$Uri, [string]$Destination, [long]$MaximumBytes, [switch]$PrivateHealth)

    $handler = [System.Net.Http.HttpClientHandler]::new()
    $handler.AllowAutoRedirect = -not $PrivateHealth
    $handler.UseProxy = -not $PrivateHealth
    $handler.MaxAutomaticRedirections = 5
    $client = [System.Net.Http.HttpClient]::new($handler)
    $client.Timeout = [TimeSpan]::FromMinutes(5)
    $response = $null
    try {
        $response = $client.GetAsync($Uri, [System.Net.Http.HttpCompletionOption]::ResponseHeadersRead).GetAwaiter().GetResult()
        [void]$response.EnsureSuccessStatusCode()
        $finalUri = $response.RequestMessage.RequestUri
        if ($PrivateHealth) {
            if ($finalUri.AbsoluteUri -cne "$ServerUrl/healthz" -or $response.StatusCode -ne 200) { throw 'Private HTTP health check failed' }
        } elseif ($finalUri.Scheme -ne 'https') { throw "download redirected outside HTTPS: $finalUri" }
        if ($response.Content.Headers.ContentLength -and $response.Content.Headers.ContentLength -gt $MaximumBytes) {
            throw "download exceeds $MaximumBytes bytes"
        }
        $inputStream = $response.Content.ReadAsStreamAsync().GetAwaiter().GetResult()
        $outputStream = $null
        try {
            $outputStream = [System.IO.File]::Open($Destination, [System.IO.FileMode]::CreateNew, [System.IO.FileAccess]::Write, [System.IO.FileShare]::None)
            $buffer = New-Object byte[] 65536
            [long]$written = 0
            while (($read = $inputStream.Read($buffer, 0, $buffer.Length)) -gt 0) {
                $written += $read
                if ($written -gt $MaximumBytes) { throw "download exceeds $MaximumBytes bytes" }
                $outputStream.Write($buffer, 0, $read)
            }
        } finally {
            if ($outputStream) { $outputStream.Dispose() }
            $inputStream.Dispose()
        }
        return $finalUri
    } finally {
        if ($response) { $response.Dispose() }
        $client.Dispose()
        $handler.Dispose()
    }
}

function Protect-TemporaryDirectory {
    param([string]$Path)

    $item = Get-Item -LiteralPath $Path -Force
    if (-not $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "$Path must be a real directory, not a reparse point or another file type"
    }
    $systemSid = [Security.Principal.SecurityIdentifier]::new('S-1-5-18')
    $adminSid = [Security.Principal.SecurityIdentifier]::new('S-1-5-32-544')
    $acl = [Security.AccessControl.DirectorySecurity]::new()
    $acl.SetAccessRuleProtection($true, $false)
    $acl.SetOwner($adminSid)
    $inheritance = [Security.AccessControl.InheritanceFlags]::ContainerInherit -bor [Security.AccessControl.InheritanceFlags]::ObjectInherit
    foreach ($sid in @($systemSid, $adminSid)) {
        $rule = [Security.AccessControl.FileSystemAccessRule]::new(
            $sid,
            [Security.AccessControl.FileSystemRights]::FullControl,
            $inheritance,
            [Security.AccessControl.PropagationFlags]::None,
            [Security.AccessControl.AccessControlType]::Allow
        )
        [void]$acl.AddAccessRule($rule)
    }
    Set-Acl -LiteralPath $Path -AclObject $acl -ErrorAction Stop
    $check = Get-Acl -LiteralPath $Path -ErrorAction Stop
    if (-not $check.AreAccessRulesProtected) { throw 'temporary directory still inherits access rules' }
    if ($check.GetOwner([Security.Principal.SecurityIdentifier]).Value -ne $adminSid.Value) {
        throw 'temporary directory owner is not the local Administrators group'
    }
    $allowed = @($systemSid.Value, $adminSid.Value)
    $present = @{}
    foreach ($rule in $check.Access) {
        $sid = $rule.IdentityReference.Translate([Security.Principal.SecurityIdentifier]).Value
        if ($rule.AccessControlType -ne [Security.AccessControl.AccessControlType]::Allow -or $allowed -notcontains $sid) {
            throw "temporary directory contains an unexpected access rule for $sid"
        }
        if (($rule.FileSystemRights -band [Security.AccessControl.FileSystemRights]::FullControl) -eq [Security.AccessControl.FileSystemRights]::FullControl) {
            $present[$sid] = $true
        }
    }
    foreach ($sid in $allowed) {
        if (-not $present.ContainsKey($sid)) { throw "temporary directory is missing full control for $sid" }
    }
}

function Clear-WorkerReadiness {
    if (-not (Test-Path -LiteralPath $readyPath)) { return }
    $item = Get-Item -LiteralPath $readyPath -Force
    if ($item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "$readyPath must be a regular file, not a reparse point or directory"
    }
    Remove-Item -LiteralPath $readyPath -Force
}

function Assert-WorkerTaskOnline {
    $task = Get-ScheduledTask -TaskName $taskName -ErrorAction Stop
    if ($task.State -ne 'Running') {
        Start-ScheduledTask -TaskName $taskName
        Start-Sleep -Seconds 1
    }
    Write-Host "Waiting up to $connectionTimeoutSeconds seconds for the authenticated worker control session..."
    $deadline = [DateTime]::UtcNow.AddSeconds($connectionTimeoutSeconds)
    $stableSince = $null
    while ([DateTime]::UtcNow -lt $deadline) {
        $task = Get-ScheduledTask -TaskName $taskName -ErrorAction Stop
        if ($task.State -ne 'Running') {
            $result = (Get-ScheduledTaskInfo -TaskName $taskName -ErrorAction Stop).LastTaskResult
            throw "worker health check failed: task stopped before connecting to RSCTF (state=$($task.State), lastResult=$result)"
        }
        if (Test-Path -LiteralPath $readyPath -PathType Leaf) {
            if ($null -eq $stableSince) {
                $stableSince = [DateTime]::UtcNow
            } elseif (([DateTime]::UtcNow - $stableSince).TotalSeconds -ge 3) {
                Write-Host 'Worker health check passed: mTLS control session accepted by RSCTF.' -ForegroundColor Green
                return
            }
        } else {
            $stableSince = $null
        }
        Start-Sleep -Seconds 1
    }
    throw "worker health check timed out: no stable mTLS control session was established; the worker remains installed but offline. Check outbound access to the controlAddress in $stateDirectory\worker.json"
}

function Uninstall-Worker {
    if (-not (Get-Command docker.exe -ErrorAction SilentlyContinue)) {
        throw 'Docker must be available so uninstall can verify that no managed workloads remain'
    }
    & docker.exe info *> $null
    if ($LASTEXITCODE -ne 0) {
        throw 'Docker must be running so uninstall can verify that no managed workloads remain'
    }
    $managedContainers = @(& docker.exe ps --all --quiet --filter 'label=io.rsctf.worker.managed=true')
    if ($LASTEXITCODE -ne 0) { throw 'could not inspect RSCTF-managed containers' }
    $managedNetworks = @(& docker.exe network ls --quiet --filter 'label=io.rsctf.worker.managed=true')
    if ($LASTEXITCODE -ne 0) { throw 'could not inspect RSCTF-managed networks' }
    if ($managedContainers.Count -ne 0 -or $managedNetworks.Count -ne 0) {
        throw 'RSCTF-managed containers or networks still exist; drain this worker and remove its workloads before uninstalling'
    }

    Write-Warning 'This permanently deletes the local worker certificate and configuration.'
    Write-Warning 'Disable this worker in RSCTF Admin first so its certificate is rejected.'
    $confirmation = Read-Host 'Type REMOVE to uninstall this worker'
    if ($confirmation -cne 'REMOVE') { throw 'worker uninstall was cancelled' }
    $confirmation = $null

    $task = Get-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
    if ($task) {
        Stop-ScheduledTask -TaskName $taskName -ErrorAction SilentlyContinue
        Unregister-ScheduledTask -TaskName $taskName -Confirm:$false
    }
    foreach ($directory in @((Split-Path -Parent $agentPath), $stateDirectory)) {
        if (-not (Test-Path -LiteralPath $directory)) { continue }
        $item = Get-Item -LiteralPath $directory -Force
        if (-not $item.PSIsContainer -or ($item.Attributes -band [IO.FileAttributes]::ReparsePoint)) {
            throw "$directory is not a real directory; refusing recursive removal"
        }
        Remove-Item -LiteralPath $directory -Recurse -Force
    }

    $ownerLabel = (& docker.exe volume inspect --format '{{ index .Labels "io.rsctf.worker.daemon-owner" }}' rsctf-worker-owner 2>$null)
    if ($LASTEXITCODE -eq 0 -and -not [string]::IsNullOrWhiteSpace($ownerLabel)) {
        & docker.exe volume rm rsctf-worker-owner | Out-Null
        if ($LASTEXITCODE -ne 0) { throw 'could not remove the RSCTF Docker ownership marker' }
    }
    Write-Host 'RSCTF worker software and local identity were removed.' -ForegroundColor Green
    Write-Host 'The Admin worker record is retained for audit history; keep it Disabled.'
}

try {
    $identity = [Security.Principal.WindowsIdentity]::GetCurrent()
    $principal = [Security.Principal.WindowsPrincipal]::new($identity)
    if (-not $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
        throw 'run this command from an Administrator PowerShell window'
    }
    if ($Uninstall) {
        if ($ServerUrl -or $Version -or $AllowHttpFrom) { throw '-Uninstall cannot be combined with install options' }
        Uninstall-Worker
        return
    }
    if ([string]::IsNullOrWhiteSpace($ServerUrl)) {
        throw '-ServerUrl is required unless -Uninstall is used'
    }
    if ($AllowHttpFrom) { Assert-PrivateRoute }
    elseif ($ServerUrl -notmatch '^https://') { throw '-ServerUrl requires HTTPS' }
    $presentIdentityNames = @($identityNames | Where-Object {
        Test-Path -LiteralPath (Join-Path $stateDirectory $_) -PathType Leaf
    })
    if ($presentIdentityNames.Count -ne 0 -and $presentIdentityNames.Count -ne $identityNames.Count) {
        throw 'the worker state directory contains an incomplete identity; revoke that worker and clean the state deliberately before enrolling again'
    }
    $existingEnrollment = $presentIdentityNames.Count -eq $identityNames.Count
    Clear-WorkerReadiness
    New-Item -ItemType Directory -Path $temporaryDirectory -ErrorAction Stop | Out-Null
    Protect-TemporaryDirectory -Path $temporaryDirectory
    $healthPath = Join-Path $temporaryDirectory 'healthz'
    [void](Get-HttpsFile -Uri "$ServerUrl/healthz" -Destination $healthPath -MaximumBytes 16 -PrivateHealth:([bool]$AllowHttpFrom))
    $healthBody = [System.IO.File]::ReadAllText($healthPath)
    if ($healthBody -cne 'ok') {
        throw 'RSCTF health check returned an unexpected response; installation did not start'
    }
    Write-Host "Verified RSCTF server health at $ServerUrl/healthz."

    if (-not $Version) {
        $probePath = Join-Path $temporaryDirectory 'latest'
        $latestUri = Get-HttpsFile -Uri "$releaseBase/latest" -Destination $probePath -MaximumBytes 1048576
        $prefix = "$releaseBase/tag/"
        if (-not $latestUri.AbsoluteUri.StartsWith($prefix, [StringComparison]::Ordinal)) {
            throw "latest release redirected to an unexpected URL: $latestUri"
        }
        $Version = $latestUri.AbsoluteUri.Substring($prefix.Length)
        if ($Version -notmatch '^v[0-9]+\.[0-9]+\.[0-9]+$') { throw 'latest release does not use a vX.Y.Z tag' }
    }

    $downloadBase = "$releaseBase/download/$Version"
    [void](Get-HttpsFile -Uri "$downloadBase/install-worker.ps1" -Destination $installerPath -MaximumBytes 1048576)
    [void](Get-HttpsFile -Uri "$downloadBase/SHA256SUMS" -Destination $checksumPath -MaximumBytes 1048576)
    $checksumLines = @(Get-Content -LiteralPath $checksumPath | Where-Object {
        $_ -match '^([0-9A-Fa-f]{64})  install-worker\.ps1$'
    })
    if ($checksumLines.Count -ne 1) { throw 'SHA256SUMS must contain exactly one checksum for install-worker.ps1' }
    $expectedHash = [Regex]::Match($checksumLines[0], '^([0-9A-Fa-f]{64})').Groups[1].Value.ToLowerInvariant()
    $actualHash = (Get-FileHash -LiteralPath $installerPath -Algorithm SHA256).Hash.ToLowerInvariant()
    if ($actualHash -ne $expectedHash) { throw 'SHA-256 verification failed for install-worker.ps1' }
    & powershell.exe -NoLogo -NoProfile -ExecutionPolicy Bypass -File $installerPath -Version $Version
    if ($LASTEXITCODE -ne 0) { throw "worker installer exited with code $LASTEXITCODE" }
    & $agentPath doctor
    if ($LASTEXITCODE -ne 0) {
        throw 'worker runtime preflight failed before enrollment; fix Docker storage/runtime configuration and rerun this command'
    }

    if (-not $existingEnrollment) {
        Write-Warning 'This host/VM must be dedicated to RSCTF challenge workloads and must not hold unrelated secrets.'
        $hostConfirmation = Read-Host 'Type DEDICATED to continue'
        if ($hostConfirmation -cne 'DEDICATED') { throw 'dedicated worker-host confirmation was not provided' }
        $hostConfirmation = $null
        $secureToken = Read-Host 'One-time enrollment token' -AsSecureString
        $tokenPointer = [Runtime.InteropServices.Marshal]::SecureStringToBSTR($secureToken)
        $originalNoProxy = $env:NO_PROXY
        try {
            $options = @()
            if ($AllowHttpFrom) {
                Assert-PrivateRoute
                $env:NO_PROXY = ([Uri]$ServerUrl).Host
                $options = @('--allow-insecure-enrollment')
            }
            $plainToken = [Runtime.InteropServices.Marshal]::PtrToStringBSTR($tokenPointer)
            if ([string]::IsNullOrWhiteSpace($plainToken)) { throw 'the enrollment token must not be empty' }
            $plainToken | & $agentPath enroll --server-url $ServerUrl --token-stdin --state-dir $stateDirectory --windows-service-account 'S-1-5-18' @options
            if ($LASTEXITCODE -ne 0) { throw "worker enrollment exited with code $LASTEXITCODE" }
        } finally {
            $env:NO_PROXY = $originalNoProxy
            if ($tokenPointer -ne [IntPtr]::Zero) { [Runtime.InteropServices.Marshal]::ZeroFreeBSTR($tokenPointer) }
            $plainToken = $null
            $secureToken.Dispose()
        }
    }

    Assert-WorkerTaskOnline
    if ($existingEnrollment) {
        Write-Host 'RSCTF worker updated and restarted; the existing mTLS identity was preserved.' -ForegroundColor Green
    } else {
        Write-Host 'RSCTF worker installed, enrolled, and started successfully.' -ForegroundColor Green
    }
} finally {
    if (Test-Path -LiteralPath $temporaryDirectory) {
        Remove-Item -LiteralPath $temporaryDirectory -Recurse -Force
    }
}
