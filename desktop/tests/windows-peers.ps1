# Run in a fresh Windows PowerShell process with Git for Windows and the Radicle
# toolchain on PATH. The test only connects its two temporary profiles to each other.
$ErrorActionPreference = 'Stop'
$root = Join-Path $env:TEMP ('rad-' + [guid]::NewGuid().ToString('N').Substring(0,8))
$null = New-Item -ItemType Directory -Path $root
$started = @()

function Invoke-Checked([string]$program, [string[]]$arguments) {
    & $program @arguments
    if ($LASTEXITCODE -ne 0) { throw "$program $($arguments -join ' ') exited $LASTEXITCODE" }
}

function Start-TestPeer([string]$alias) {
    $env:RAD_HOME = Join-Path $root $alias
    # Disposable keys have no passphrase, so the test doesn't touch ssh-agent.
    '' | rad auth --alias $alias --stdin | Out-Host
    if ($LASTEXITCODE -ne 0) { throw "Identity creation failed for $alias" }
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    $port = $listener.LocalEndpoint.Port
    $listener.Stop()
    $config = @{
        preferredSeeds = @()
        node = @{ alias = $alias; listen = @("127.0.0.1:$port"); peers = @{type = 'static'}; connect = @() }
    }
    $json = $config | ConvertTo-Json -Depth 6
    [IO.File]::WriteAllText((Join-Path $env:RAD_HOME 'config.json'), $json)
    # A detached Windows child can inherit PowerShell's native pipeline handles.
    # Wait for the CLI itself, independently of the daemon it starts.
    $info = [Diagnostics.ProcessStartInfo]::new((Get-Command rad.exe).Source, 'node start')
    $info.UseShellExecute = $false
    $start = [Diagnostics.Process]::Start($info)
    try {
        if (!$start.WaitForExit(20000)) { throw "Node startup timed out for $alias" }
        if ($start.ExitCode -ne 0) { throw "Node startup failed for $alias (exit $($start.ExitCode))" }
    } finally { $start.Dispose() }
    $nid = (Invoke-Checked rad @('node','status','--only','nid')).Trim()
    return @{ Home = $env:RAD_HOME; Nid = $nid; Port = $port }
}

Push-Location $root
try {
    Get-Command git,rad,radicle-node,git-remote-rad -CommandType Application | Select-Object Name,Source | Out-Host
    Invoke-Checked git @('--version')
    Invoke-Checked rad @('--version')
    $alice = Start-TestPeer 'alice'
    $started += $alice
    $bob = Start-TestPeer 'bob'
    $started += $bob
    Invoke-Checked rad @('node','connect',"$($alice.Nid)@127.0.0.1:$($alice.Port)",'--timeout','15s')

    $env:RAD_HOME = $alice.Home
    Invoke-Checked git @('init','-b','main','original')
    Set-Location original
    Invoke-Checked git @('config','user.name','Radicle Windows Test')
    Invoke-Checked git @('config','user.email','radicle-windows@example.invalid')
    Invoke-Checked git @('config','commit.gpgsign','false')
    Set-Content -Encoding ascii README.md 'Windows peer test'
    Invoke-Checked git @('add','README.md')
    Invoke-Checked git @('commit','-m','Initial commit')
    Invoke-Checked rad @('init','--name','windows-test','--description','Local loopback test','--public','--default-branch','main','--no-confirm')
    $rid = (Invoke-Checked rad @('inspect','--rid')).Trim()
    Add-Content -Encoding ascii README.md 'Pushed on Windows'
    Invoke-Checked git @('commit','-am','Push from Windows')
    Invoke-Checked git @('push','rad','main')
    $expected = (Invoke-Checked git @('rev-parse','HEAD')).Trim()
    Invoke-Checked git @('switch','-c','patch-test')
    Add-Content -Encoding ascii README.md 'Patch from Windows'
    Invoke-Checked git @('commit','-am','Change proposed from Windows')
    Invoke-Checked git @('push','-o','patch.message=Windows peer patch','rad','HEAD:refs/patches')

    $env:RAD_HOME = $bob.Home
    Set-Location $root
    Invoke-Checked rad @('clone',$rid,'replica','--seed',$alice.Nid,'--timeout','30s')
    Set-Location replica
    $actual = (Invoke-Checked git @('rev-parse','HEAD')).Trim()
    if ($actual -ne $expected) { throw "Peer checkout is $actual, expected $expected" }
    $patches = Invoke-Checked rad @('patch','list')
    if (($patches -join "`n") -notmatch 'Windows peer patch') { throw 'Patch missing on the second peer' }
    Write-Output "PASS: two native peers replicated commit $expected and its patch ($rid)."
} finally {
    foreach ($peer in $started) {
        $env:RAD_HOME = $peer.Home
        & rad node stop | Out-Host
    }
    Pop-Location
    Write-Output "Test profiles and logs: $root"
}
