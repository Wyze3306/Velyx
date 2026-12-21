# Puts the built DLL into a stand-in for the game with the built injector, the way
# a player would, then reads the client's own log to see that it started and drew.
param([string]$Binaries = 'build/bin/Release')
$ErrorActionPreference = 'Stop'

$folder = Join-Path ([IO.Path]::GetTempPath()) "velyx-injection-$PID"
New-Item -ItemType Directory -Force $folder | Out-Null
Copy-Item "$Binaries/Velyx.dll", "$Binaries/Velyx-Injector.exe" $folder
Copy-Item "$Binaries/velyx_injection_target.exe" "$folder/Minecraft.Windows.exe"
# The client starts a new log each time.
$log = Join-Path $env:APPDATA 'Velyx/logs/velyx.log'
$before = if (Test-Path $log) { Get-Content $log -Raw } else { '' }

function Invoke-Injector([int]$Expected, [string]$What) {
    $run = Start-Process "$folder/Velyx-Injector.exe" '--inject' -PassThru -Wait
    if ($run.ExitCode -ne $Expected) { throw "$What`: exit code $($run.ExitCode) instead of $Expected" }
    Write-Host "$What`: ok"
}

$game = $null
try {
    Invoke-Injector 10 'No game'

    $game = Start-Process "$folder/Minecraft.Windows.exe" '90' -PassThru
    Start-Sleep 2
    if ($game.HasExited) { throw "The stand-in for the game left with code $($game.ExitCode)" }

    Invoke-Injector 0 'Injection'
    $wanted = 'ready: ', 'renderer ready'
    $deadline = (Get-Date).AddSeconds(30)
    do {
        Start-Sleep -Milliseconds 300
        $text = if (Test-Path $log) { Get-Content $log -Raw } else { '' }
        if ($text -eq $before) { $text = '' }
        $missing = $wanted | Where-Object { "$text" -notmatch [regex]::Escape($_) }
    } while ($missing -and (Get-Date) -lt $deadline -and !$game.HasExited)
    if ($missing) { Write-Host $text; throw "The client never logged: $($missing -join ', ')" }
    Write-Host 'The client started and draws: ok'

    Invoke-Injector 7 'Second injection refused'
    Start-Sleep 2
    if ($game.HasExited) { Write-Host (Get-Content $log -Raw); throw "The game crashed with code $($game.ExitCode)" }
    Write-Host 'The game is still running: ok'
} finally {
    if ($game -and !$game.HasExited) { Stop-Process -InputObject $game }
    Start-Sleep 1
    Remove-Item -Recurse -Force $folder -ErrorAction SilentlyContinue
}
exit 0
