$ErrorActionPreference = 'Stop'

$moduleDir = Join-Path $PSScriptRoot 'app-window-run'
$modules = @(
    'setup.ps1',
    'package-mode.ps1',
    'summary.ps1',
    'logs.ps1',
    'placement.ps1',
    'window.ps1',
    'console-watcher.ps1',
    'processes.ps1',
    'app.ps1',
    'pictures.ps1',
    'keyboard.ps1',
    'second-start.ps1',
    'run-first.ps1',
    'run-second.ps1',
    'run-third.ps1',
    'run-fourth.ps1',
    'run-fatal-startup.ps1',
    'run-drag.ps1',
    'run-home-project.ps1',
    'run-draft-rows.ps1',
    'run-sidebar-discard.ps1',
    'run-welcome-gate.ps1',
    'run-settings-light.ps1',
    'run-settings-search.ps1',
    'first_send.ps1',
    'run-providers.ps1',
    'run-chooser.ps1',
    'run-thread-actions.ps1',
    'short-run-ui.ps1',
    'run-keyboard-bindings.ps1',
    'short-run-server.ps1',
    'short-run-core.ps1',
    'short-run-part1.ps1',
    'short-run-part2.ps1',
    'short-run-part3.ps1',
    'short-run.ps1',
    'run-folder-dialog.ps1',
    'run-hints-and-notices.ps1',
    'timeline.ps1',
    'work_panel.ps1',
    'run-file-diff.ps1',
    'run-quiet-wait.ps1',
    'run-scroll-bars.ps1',
    'run-window-frame-and-clock.ps1',
    'main.ps1'
)
foreach ($module in $modules) {
    . (Join-Path $moduleDir $module)
}

$exitCode = 0
try {
    Initialize-NativeWindowApi
    Invoke-AppWindowRun
} catch {
    Add-Failure "Unhandled error: $($_.Exception.Message)"
} finally {
    $exitCode = Complete-RunCleanup
}
exit $exitCode
