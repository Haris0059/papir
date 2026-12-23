# Window smoke test of a packaged reader. It types into the foreground window
# and takes whole-screen pictures: meant for a throwaway CI runner.
# Usage: scripts/smoke-windows.ps1 <package dir> <print_proto.exe> <output dir>
param([string]$Package, [string]$Generator, [string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -Namespace Win -Name Api -MemberDefinition @'
[DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
[DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
[DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern int GetWindowTextW(IntPtr window, System.Text.StringBuilder text, int size);
[StructLayout(LayoutKind.Sequential)] public struct Rect { public int Left, Top, Right, Bottom; }
[DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
'@
[void][Win.Api]::SetProcessDPIAware()

$Package = (Resolve-Path $Package).Path
$Generator = (Resolve-Path $Generator).Path
$Out = (New-Item -ItemType Directory -Force $Out).FullName
$exe = "$Package\reader.exe"
$work = (New-Item -ItemType Directory -Force "$env:TEMP\papir-smoke-$PID").FullName
$title = 'Računi 12.2026'
$script:failed = $false

function Log($text) { $text | Tee-Object -FilePath "$Out\results.txt" -Append | Write-Host }
function Fail($text) { Log "FAIL $text"; $script:failed = $true }
function Check($name, $got, $wanted) {
  if ($got -ceq $wanted) { Log "ok   $name" } else { Fail "$name`: got '$got', wanted '$wanted'" }
}

function Start-Reader($path, [string[]]$arguments) {
  $info = [Diagnostics.ProcessStartInfo]::new($path)
  $arguments | ForEach-Object { $info.ArgumentList.Add($_) }
  $info.WorkingDirectory = $work
  $info.UseShellExecute = $false
  $info.RedirectStandardOutput = $true
  $info.RedirectStandardError = $true
  [Diagnostics.Process]::Start($info)
}

function Invoke-Reader($path, [string[]]$arguments) {
  $p = Start-Reader $path $arguments
  $text = $p.StandardOutput.ReadToEndAsync()
  if (-not $p.WaitForExit(30000)) { $p.Kill(); return @{ Code = 'hung'; Text = '' } }
  @{ Code = $p.ExitCode; Text = $text.Result }
}

# Saves the whole screen; returns a hash of the window's part only, so that the
# taskbar clock does not count as a reaction.
function Save-Screen($file, $window) {
  $screen = [Windows.Forms.Screen]::PrimaryScreen.Bounds
  $bitmap = [Drawing.Bitmap]::new($screen.Width, $screen.Height)
  $graphics = [Drawing.Graphics]::FromImage($bitmap)
  $graphics.CopyFromScreen($screen.Location, [Drawing.Point]::Empty, $screen.Size)
  $bitmap.Save($file)
  $rect = [Win.Api+Rect]::new()
  [void][Win.Api]::GetWindowRect($window, [ref]$rect)
  $area = [Drawing.Rectangle]::FromLTRB($rect.Left, $rect.Top, $rect.Right, $rect.Bottom)
  $area.Intersect([Drawing.Rectangle]::new(0, 0, $screen.Width, $screen.Height))
  $crop = $bitmap.Clone($area, $bitmap.PixelFormat)
  $stream = [IO.MemoryStream]::new()
  $crop.Save($stream, [Drawing.Imaging.ImageFormat]::Bmp)
  $stream.Position = 0
  (Get-FileHash -InputStream $stream).Hash
  $crop.Dispose(); $graphics.Dispose(); $bitmap.Dispose()
}

# Waits until the window stops changing: a late drawing of the previous key must
# not count as the reaction to the next one. Returns the hash of that picture.
function Wait-Still($file, $window) {
  $last = Save-Screen $file $window
  foreach ($try in 1..30) {
    Start-Sleep -Milliseconds 400
    $now = Save-Screen $file $window
    if ($now -eq $last) { return $now }
    $last = $now
  }
  throw "the window never stops changing ($file)"
}

# Returns the hash of the picture after the key.
function Press($p, $key, $name) {
  $window = $p.MainWindowHandle
  $before = Wait-Still "$work\now.png" $window
  [Windows.Forms.SendKeys]::SendWait($key)
  foreach ($try in 1..25) {
    Start-Sleep -Milliseconds 200
    $now = Save-Screen "$Out\$name.png" $window
    if ($now -ne $before) { break }
  }
  $now = Wait-Still "$Out\$name.png" $window
  if ($now -ne $before) { Log "ok   $name`: reacts to $key" } else { Fail "$name`: no reaction to $key" }
  $p.Refresh()
  if (-not $p.HasExited -and -not $p.Responding) { Fail "$name`: the window does not respond" }
  $now
}

function Test-Window($lang, $theme) {
  $v = "$lang-$theme"
  Copy-Item "$work\300.pdf" "$work\doc.pdf"
  $watch = [Diagnostics.Stopwatch]::StartNew()
  $p = Start-Reader $exe @('--title', $title, '--lang', $lang, '--theme', $theme, 'doc.pdf')
  try {
    while ($p.MainWindowHandle -eq 0 -and -not $p.HasExited -and $watch.Elapsed.TotalSeconds -lt 30) {
      Start-Sleep -Milliseconds 100
      $p.Refresh()
    }
    if ($p.HasExited -or $p.MainWindowHandle -eq 0) {
      if (-not $p.HasExited) { $p.Kill() }
      Fail "$v`: no window, exit $($p.ExitCode): $($p.StandardError.ReadToEnd())"
      return
    }
    Log "     $v`: window after $($watch.ElapsedMilliseconds) ms"
    Start-Sleep -Seconds 2
    $p.Refresh()
    $text = [Text.StringBuilder]::new(256)
    [void][Win.Api]::GetWindowTextW($p.MainWindowHandle, $text, $text.Capacity)
    Check "$v`: title" $text.ToString() $title
    $front = [Win.Api]::GetForegroundWindow() -eq $p.MainWindowHandle
    Check "$v`: foreground" $front $true
    # So that the keys can still be tested.
    if (-not $front) { [void][Win.Api]::SetForegroundWindow($p.MainWindowHandle) }
    $warp = [bool]($p.Modules | Where-Object ModuleName -Match '^d3d10warp')
    Log "     $v`: software renderer (WARP) loaded: $warp"
    [void](Save-Screen "$Out\$v-1-open.png" $p.MainWindowHandle)
    $rect = [Win.Api+Rect]::new()
    [void][Win.Api]::GetWindowRect($p.MainWindowHandle, [ref]$rect)
    $area = [Windows.Forms.Screen]::PrimaryScreen.WorkingArea
    $window = [Drawing.Rectangle]::FromLTRB($rect.Left, $rect.Top, $rect.Right, $rect.Bottom)
    if ($area.Contains($window)) { Log "ok   $v`: inside the working area" }
    else { Fail "$v`: window $window reaches outside the working area $area" }
    Remove-Item "$work\doc.pdf"
    [void](Press $p '{PGDN}' "$v-2-pgdn")
    [void](Press $p '{END}' "$v-3-end")
    $page = Press $p '{+}' "$v-4-zoom"
    [void](Press $p '{F1}' "$v-5-help")
    Check "$v`: Esc closes the key list" (Press $p '{ESC}' "$v-6-help-closed") $page
    [void](Press $p '{F10}' "$v-7-print")
    # Only Esc while the print dialog is open: Enter would print.
    Check "$v`: Esc closes the print dialog" (Press $p '{ESC}' "$v-8-print-closed") $page
    $p.Refresh()
    if ($p.HasExited) { Fail "$v`: the program ended early, exit $($p.ExitCode)"; return }
    Log "     $v`: peak memory $([int]($p.PeakWorkingSet64 / 1MB)) MiB"
    [Windows.Forms.SendKeys]::SendWait('{ESC}')
    if (-not $p.WaitForExit(10000)) { Fail "$v`: Esc did not close the window"; return }
    Check "$v`: exit code" $p.ExitCode 0
  } finally {
    if (-not $p.HasExited) { $p.Kill(); $p.WaitForExit() }
  }
}

Get-CimInstance Win32_VideoController | ForEach-Object { Log "     video: $($_.Name)" }
Log "     screen: $([Windows.Forms.Screen]::PrimaryScreen.Bounds.Size)"

$run = Invoke-Reader $exe @('--version')
Check '--version prints 0.1.0' $run.Text.Replace("`r`n", "`n") "0.1.0`n"
$env:PAPIR_PDFIUM_DIR = $Package
& $Generator generate 300 "$work\300.pdf"
if ($LASTEXITCODE -ne 0) { throw 'cannot generate the test document' }
$env:PAPIR_PDFIUM_DIR = $null
'nothing' | Set-Content "$work\not.pdf"
Check 'no arguments' (Invoke-Reader $exe @()).Code 2
Check 'wrong argument' (Invoke-Reader $exe @('--lang', 'de', '300.pdf')).Code 2
Check 'missing file' (Invoke-Reader $exe @('missing.pdf')).Code 3
Check 'not a PDF' (Invoke-Reader $exe @('not.pdf')).Code 3
# PDFium is taken only from beside the program, not from the current folder.
[void](New-Item -ItemType Directory -Force "$work\alone")
Copy-Item $exe "$work\alone\"
Copy-Item "$Package\pdfium.dll" $work
Check 'no PDFium beside the program' (Invoke-Reader "$work\alone\reader.exe" @('300.pdf')).Code 4
Remove-Item "$work\pdfium.dll"

Test-Window bs light
Test-Window en dark
Test-Window bs dark
Test-Window en light

Remove-Item -Recurse -Force $work
if ($script:failed) { Log 'SOME CHECKS FAILED'; exit 1 }
Log 'ALL PASSED'
