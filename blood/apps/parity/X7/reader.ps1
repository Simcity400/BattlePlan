# Reads a window as a screen reader would, through Windows' own UI Automation, and uses some of what it offers.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object System.Text.UTF8Encoding $false
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
Add-Type -Namespace X7 -Name Native -MemberDefinition '[DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern System.IntPtr FindWindowW(string c, string n);'
$window = [X7.Native]::FindWindowW([NullString]::Value, 'X7')
$root = [System.Windows.Automation.AutomationElement]::FromHandle($window)
$walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
# The program sends its tree after the first question.
for ($i = 0; $i -lt 50 -and $null -eq $walker.GetFirstChild($root); $i++) { Start-Sleep -Milliseconds 100 }
$found = @{}
function Show($element, $depth) {
    $c = $element.Current
    $r = $c.BoundingRectangle
    $line = "$('  ' * $depth)$($c.ControlType.ProgrammaticName -replace 'ControlType\.') '$($c.Name)' help '$($c.HelpText)' at $($r.X),$($r.Y) $($r.Width)x$($r.Height) enabled $($c.IsEnabled) focusable $($c.IsKeyboardFocusable) control $($c.IsControlElement) content $($c.IsContentElement) class '$($c.ClassName)' kind '$($c.LocalizedControlType)'"
    $line += " place $($element.GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::PositionInSetProperty)) of $($element.GetCurrentPropertyValue([System.Windows.Automation.AutomationElement]::SizeOfSetProperty))"
    foreach ($pattern in $element.GetSupportedPatterns()) {
        $name = $pattern.ProgrammaticName -replace 'PatternIdentifiers\.Pattern'
        $is = $element.GetCurrentPattern($pattern)
        $line += " | $name"
        switch ($name) {
            'Toggle' { $line += " $($is.Current.ToggleState)" }
            'Value' { $line += " '$($is.Current.Value)' readonly $($is.Current.IsReadOnly)" }
            'RangeValue' { $line += " $($is.Current.Value) $($is.Current.Minimum) $($is.Current.Maximum) $($is.Current.SmallChange)" }
            'ExpandCollapse' { $line += " $($is.Current.ExpandCollapseState)" }
            'SelectionItem' { $line += " $($is.Current.IsSelected)" }
            'Window' { $line += " modal $($is.Current.IsModal)" }
        }
    }
    $line
    $script:found[($c.Name -split ' ')[0]] = $element
    for ($child = $walker.GetFirstChild($element); $null -ne $child; $child = $walker.GetNextSibling($child)) { Show $child ($depth + 1) }
}
Show $root 0
function Use($name, $pattern, $what) { & $what $found[$name].GetCurrentPattern($pattern::Pattern); Start-Sleep -Milliseconds 150 }
Use 'Link' ([System.Windows.Automation.InvokePattern]) { $args[0].Invoke() }
Use 'CheckBox' ([System.Windows.Automation.TogglePattern]) { $args[0].Toggle() }
Use 'Slider' ([System.Windows.Automation.RangeValuePattern]) { $args[0].SetValue(4.5) }
Use 'TextInput' ([System.Windows.Automation.ValuePattern]) { $args[0].SetValue("Gr$([char]0xF6)$([char]0xDF)e") }
$found['Tab'].SetFocus()
Start-Sleep -Milliseconds 300
