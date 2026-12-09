# Tenebraetermy shell integration for PowerShell (PowerShell 7 and Windows PowerShell 5.1).
#
# Add to the end of your profile (notepad $PROFILE), after any prompt theme (oh-my-posh, starship):
#     if ($env:TERM_PROGRAM -eq 'tenebraetermy') { . C:\path\to\tenebraetermy\shell-integration\tenebraetermy.ps1 }
#
# Marks prompts and commands (OSC 133) and reports the current folder (OSC 7), for jumping
# between prompts (Ctrl+Shift+Up/Down), copying the last command's output (Ctrl+Shift+G),
# "command finished" notifications and opening new tabs in the right folder.

if ($global:__TenebraetermyLoaded -or $Host.Name -ne 'ConsoleHost') { return }
$global:__TenebraetermyLoaded = $true

$global:__TenebraetermyOriginalPrompt = $function:prompt
# The command line that loads this script counts as already reported.
$global:__TenebraetermyLastHistoryId = if ($MyInvocation.HistoryId -gt 0) { $MyInvocation.HistoryId } else { (Get-History -Count 1).Id }
$global:__TenebraetermyLastError = if ($global:Error.Count) { $global:Error[0] }

# The folder as a file:// URL path: C:\My Files -> /C:/My%20Files (UTF-8, percent-encoded).
function global:__TenebraetermyUrlPath([string] $path) {
    $out = [System.Text.StringBuilder]::new('/')
    foreach ($byte in [System.Text.Encoding]::UTF8.GetBytes($path.Replace('\', '/'))) {
        $c = [char]$byte
        if ($byte -lt 128 -and $c -match '[A-Za-z0-9/._~:-]') { [void]$out.Append($c) }
        else { [void]$out.Append('%{0:X2}' -f $byte) }
    }
    $out.ToString()
}

function global:prompt {
    # First, before anything changes them: how the last command went.
    $ok = $global:?
    $exitCode = $global:LASTEXITCODE
    $e = [char]27; $bel = [char]7
    $marks = ''

    # A command ran if the history moved on (an empty line adds nothing). It failed with a
    # PowerShell error if there's a new one in $Error, otherwise with a program's exit code.
    $lastError = if ($global:Error.Count) { $global:Error[0] }
    $newError = -not [object]::ReferenceEquals($lastError, $global:__TenebraetermyLastError)
    $global:__TenebraetermyLastError = $lastError
    $historyId = (Get-History -Count 1).Id
    if ($historyId -ne $global:__TenebraetermyLastHistoryId) {
        $global:__TenebraetermyLastHistoryId = $historyId
        $status = if ($ok) { 0 } elseif (-not $newError -and $exitCode) { $exitCode } else { 1 }
        $marks += "$e]133;D;$status$bel"
    }

    # The current folder, when it's one on this machine's drives (not a registry path or a share).
    $location = $executionContext.SessionState.Path.CurrentLocation
    if ($location.Provider.Name -eq 'FileSystem' -and -not $location.ProviderPath.StartsWith('\\')) {
        $marks += "$e]7;file://$env:COMPUTERNAME$(__TenebraetermyUrlPath $location.ProviderPath)$bel"
    }

    # The original prompt (a theme's) sees the same $? and $LASTEXITCODE as without us.
    $global:LASTEXITCODE = $exitCode
    if (-not $ok) { Write-Error '' -ErrorAction Ignore }
    $text = if ($global:__TenebraetermyOriginalPrompt) { & $global:__TenebraetermyOriginalPrompt } else { 'PS> ' }
    $global:LASTEXITCODE = $exitCode

    "$marks$e]133;A$bel$(-join $text)$e]133;B$bel"
}

# The command starts when PSReadLine hands over the line the user entered.
if (Get-Command PSConsoleHostReadLine -ErrorAction Ignore) {
    $global:__TenebraetermyOriginalReadLine = $function:PSConsoleHostReadLine
    function global:PSConsoleHostReadLine {
        $line = & $global:__TenebraetermyOriginalReadLine
        if (-not [string]::IsNullOrWhiteSpace($line)) {
            [Console]::Write("$([char]27)]133;C$([char]7)")
        }
        $line
    }
}
