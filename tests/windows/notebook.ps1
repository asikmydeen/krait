param([Parameter(Mandatory=$true)][string]$AppFolder)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
$automation = [System.Windows.Automation.AutomationElement]
$descendants = [System.Windows.Automation.TreeScope]::Descendants
$editorName = [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, "New note")
$editType = [System.Windows.Automation.PropertyCondition]::new($automation::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit)
$editCondition = [System.Windows.Automation.AndCondition]::new($editorName, $editType)
$listCondition = [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, "Notes")
$noteCondition = [System.Windows.Automation.PropertyCondition]::new($automation::NameProperty, "Blue jay")
$process = Start-Process -PassThru -FilePath (Join-Path $AppFolder "SaanruApp.exe")
try {
    $deadline = [DateTime]::UtcNow.AddSeconds(60)
    $editor = $null
    while (!$editor -and [DateTime]::UtcNow -lt $deadline) {
        $process.Refresh()
        if ($process.HasExited) { throw "Notebook exited before showing a window (exit $($process.ExitCode))" }
        if ($process.MainWindowHandle -ne 0) {
            $window = $automation::FromHandle($process.MainWindowHandle)
            $editor = $window.FindFirst($descendants, $editCondition)
        }
        if (!$editor) { Start-Sleep -Milliseconds 200 }
    }
    if (!$editor) { throw "Notebook did not expose its edit field" }
    $editor.SetFocus()
    [System.Windows.Forms.SendKeys]::SendWait("Blue jay{ENTER}")
    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $list = $window.FindFirst($descendants, $listCondition)
        $note = if ($list) { $list.FindFirst($descendants, $noteCondition) }
        if (!$note) { Start-Sleep -Milliseconds 150 }
    } until ($note -or [DateTime]::UtcNow -ge $deadline)
    if (!$note) { throw "Submitted note did not appear in the Notes list" }
    $value = $editor.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    if ($value.Current.Value -ne "") { throw "Submitting the note did not clear the editor" }
    Write-Host "WebView2 notebook accepted a note through Windows UI Automation"
} finally {
    if (!$process.HasExited) { $process.CloseMainWindow() | Out-Null; if (!$process.WaitForExit(5000)) { $process.Kill() } }
}
