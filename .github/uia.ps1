# Lists what screen readers see of a window, and can press something in it.
#   powershell -ExecutionPolicy Bypass -File uia.ps1 -Process byo-host-winui
#   … -Press "New Note"      presses, toggles, selects or opens the first element with that name or ID
#   … -Focus "Title"         gives it the focus, and says what has it then
#   … -Watch 10              shows events for so many seconds (after -Press, if there is one)
param(
    [string]$Process = "byo-host-winui",
    [string]$Press,
    [string]$Focus,
    [int]$Watch = 0,
    [int]$Depth = 30,
    [switch]$Raw
)
$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$A = [System.Windows.Automation.AutomationElement]
# What is at a place is asked as screen readers do, as the older interface above stops at the frame of WinUI.
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
[StructLayout(LayoutKind.Sequential)] public struct Place { public int X, Y; }
[ComImport, Guid("d22108aa-8ac5-49a5-837b-37bbb3d7591e"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IElement {
    void SetFocus();
    [return: MarshalAs(UnmanagedType.SafeArray, SafeArraySubType = VarEnum.VT_I4)] int[] GetRuntimeId();
}
[ComImport, Guid("30cbe57d-d9d0-452a-ab13-7ac5ac4825ee"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
public interface IAutomation {
    void CompareElements(); void CompareRuntimeIds(); void GetRootElement(); void ElementFromHandle();
    IElement ElementFromPoint(Place at);
}
public static class Newer {
    static IAutomation all = (IAutomation)Activator.CreateInstance(Type.GetTypeFromCLSID(new Guid("ff48dba4-60ef-4201-aa87-54103eef594e")));
    public static string At(int x, int y) {
        return string.Join(".", all.ElementFromPoint(new Place { X = x, Y = y }).GetRuntimeId());
    }
}
'@
$walker = if ($Raw) { [System.Windows.Automation.TreeWalker]::RawViewWalker } else { [System.Windows.Automation.TreeWalker]::ControlViewWalker }

$ids = @(Get-Process -Name $Process | ForEach-Object { $_.Id })
$windows = @($walker.GetFirstChild($A::RootElement))
while ($windows[-1]) { $windows += $walker.GetNextSibling($windows[-1]) }
$windows = @($windows | Where-Object { $_ -and $ids -contains $_.Current.ProcessId })
if (-not $windows) { Write-Error "no window of $Process"; exit 1 }

function Describe($e) {
    $c = $e.Current
    $r = $c.BoundingRectangle
    $rect = if ($r.IsEmpty) { "-" } else { "{0:0},{1:0} {2:0}x{3:0}" -f $r.X, $r.Y, $r.Width, $r.Height }
    $more = @()
    foreach ($p in $e.GetSupportedPatterns()) {
        $n = $p.ProgrammaticName -replace "PatternIdentifiers.Pattern", ""
        $v = try {
            $x = $e.GetCurrentPattern($p).Current
            switch ($n) {
                "Toggle" { "=$($x.ToggleState)" }
                "Value" { "='$($x.Value)'" }
                "RangeValue" { "=$($x.Value) in $($x.Minimum)..$($x.Maximum)" }
                "SelectionItem" { "=$($x.IsSelected)" }
                "ExpandCollapse" { "=$($x.ExpandCollapseState)" }
                default { "" }
            }
        } catch { "=?" }
        $more += "$n$v"
    }
    foreach ($f in "HasKeyboardFocus", "IsOffscreen", "IsPassword") { if ($c.$f) { $more += $f } }
    if (-not $c.IsEnabled) { $more += "disabled" }
    "{0} '{1}' #{2} [{3}] {4}" -f ($c.ControlType.ProgrammaticName -replace "ControlType.", ""), $c.Name, $c.AutomationId, $rect, ($more -join ", ")
}

$all = New-Object System.Collections.ArrayList
$seen = @{}
$around = @{}
function Walk($e, $level) {
    $id = $e.GetRuntimeId() -join "."
    if ($seen[$id]) { Write-Output (("  " * $level) + "!! TWICE: " + (Describe $e)); return }
    $seen[$id] = $e
    [void]$all.Add($e)
    Write-Output (("  " * $level) + (Describe $e))
    if ($level -ge $Depth) { return }
    $child = $walker.GetFirstChild($e)
    $last = $null
    while ($child) {
        # Going back up has to lead here again.
        $up = $walker.GetParent($child)
        if (-not $up -or -not $up.Equals($e)) { Write-Output (("  " * $level) + "  !! the next one has another parent") }
        $around[($child.GetRuntimeId() -join ".")] = $id
        Walk $child ($level + 1)
        $last = $child
        $child = $walker.GetNextSibling($child)
    }
}
foreach ($w in $windows) { Walk $w 0 }

# What is in the middle of something should be that, or something in it. WinUI 2.6 only says its frame there, also for the buttons in the
# title that are its own, and never asks the app.
$missed = 0
foreach ($e in $all) {
    $c = $e.Current
    if ($c.IsOffscreen -or $c.ControlType.ProgrammaticName -notmatch "Button|CheckBox|TreeItem|ListItem|Edit") { continue }
    $r = $c.BoundingRectangle
    if ($r.IsEmpty) { continue }
    $id = $e.GetRuntimeId() -join "."
    $hit = [Newer]::At($r.X + $r.Width / 2, $r.Y + $r.Height / 2)
    $at = $hit
    while ($at -and $at -ne $id) { $at = $around[$at] }
    if (-not $at) { $missed++ }
}
Write-Output "$($all.Count) elements, $missed not found where they say they are"
Write-Output "focus: $(Describe $A::FocusedElement)"

function Find($name) {
    $found = $all | Where-Object { $_.Current.Name -eq $name -or $_.Current.AutomationId -eq $name } | Select-Object -First 1
    if (-not $found) { Write-Error "nothing is called $name" }
    $found
}

if ($Watch) {
    # Handlers run in other threads, so they only put what they hear into a list.
    Add-Type -ReferencedAssemblies UIAutomationClient, UIAutomationTypes, WindowsBase -TypeDefinition @"
using System; using System.Collections.Concurrent; using System.Windows.Automation;
public static class Heard {
  public static ConcurrentQueue<string> All = new ConcurrentQueue<string>();
  static string Name(object o) { try { var c = ((AutomationElement)o).Current; return c.ControlType.ProgrammaticName + " '" + c.Name + "'"; } catch { return "?"; } }
  public static void Listen(AutomationElement w) {
    Automation.AddAutomationFocusChangedEventHandler((o, a) => All.Enqueue("focus: " + Name(o)));
    Automation.AddStructureChangedEventHandler(w, TreeScope.Subtree, (o, a) => All.Enqueue("structure: " + a.StructureChangeType + " " + Name(o)));
    Automation.AddAutomationPropertyChangedEventHandler(w, TreeScope.Subtree, (o, a) => All.Enqueue(a.Property.ProgrammaticName + " = " + a.NewValue + ": " + Name(o)),
      AutomationElement.NameProperty, TogglePattern.ToggleStateProperty, ValuePattern.ValueProperty, RangeValuePattern.ValueProperty, ExpandCollapsePattern.ExpandCollapseStateProperty);
    Automation.AddAutomationEventHandler(SelectionItemPattern.ElementSelectedEvent, w, TreeScope.Subtree, (o, a) => All.Enqueue("selected: " + Name(o)));
  }
}
"@
    [Heard]::Listen($windows[0])
}

if ($Focus) {
    (Find $Focus).SetFocus()
    Start-Sleep -Milliseconds 700
    Write-Output "focus now: $(Describe $A::FocusedElement)"
}
if ($Press) {
    $e = Find $Press
    $p = $null
    if ($e.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$p)) { $p.Invoke() }
    elseif ($e.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$p)) { $p.Toggle() }
    elseif ($e.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$p)) { $p.Select() }
    elseif ($e.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$p)) { $p.Expand() }
    else { Write-Error "nobody can press $Press" }
    Start-Sleep -Milliseconds 700
    Write-Output "after that: $(try { Describe $e } catch { 'it is gone' })"
}
if ($Watch) {
    Start-Sleep -Seconds $Watch
    [Heard]::All | ForEach-Object { Write-Output "event $_" }
    [System.Windows.Automation.Automation]::RemoveAllEventHandlers()
}
if (-not (Get-Process -Name $Process -ErrorAction SilentlyContinue)) { Write-Error "$Process has ended"; exit 1 }
exit [int]($missed -gt 0)
