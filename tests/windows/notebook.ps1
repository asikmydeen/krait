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
# A busy machine is late with everything, so nothing is looked at just once.
function Wait-Until([scriptblock]$Test, [string]$Otherwise) {
    $deadline = [DateTime]::UtcNow.AddSeconds(60)
    while (!(& $Test)) {
        if ([DateTime]::UtcNow -ge $deadline) { throw $Otherwise }
        Start-Sleep -Milliseconds 100
    }
}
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
    $value = $editor.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
    # Keys go to what has the focus, and the page in the window hears of that a while later.
    Wait-Until { if ($editor.Current.HasKeyboardFocus) { $true } else { $editor.SetFocus(); $false } } "The edit field did not get the focus"
    [System.Windows.Forms.SendKeys]::SendWait("Blue jay")
    Wait-Until { $value.Current.Value -eq "Blue jay" } "The edit field does not have what was typed"
    [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
    Wait-Until {
        $list = $window.FindFirst($descendants, $listCondition)
        $list -and $list.FindFirst($descendants, $noteCondition)
    } "Submitted note did not appear in the Notes list"
    Wait-Until { $value.Current.Value -eq "" } "Submitting the note did not clear the editor"
    Write-Host "WebView2 notebook accepted a note through Windows UI Automation"
} finally {
    if (!$process.HasExited) { $process.CloseMainWindow() | Out-Null; if (!$process.WaitForExit(5000)) { $process.Kill() } }
}
