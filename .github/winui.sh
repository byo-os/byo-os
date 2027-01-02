#!/bin/bash
# Starts apps with the host for WinUI on a computer of GitHub, and uses them. The workflow has a step for each part, so one sees which
# of them it was if something hangs: GitHub only shows what a step has written after the job has ended, and never if the computer is lost.
#
#     bash .github/winui.sh apps gallery notes

screen() {
  powershell -Command "Add-Type -AssemblyName System.Windows.Forms,System.Drawing; \$all = [Windows.Forms.Screen]::PrimaryScreen.Bounds; \$picture = New-Object Drawing.Bitmap \$all.Width, \$all.Height; [Drawing.Graphics]::FromImage(\$picture).CopyFromScreen(0, 0, 0, 0, \$all.Size); \$picture.Save('$GITHUB_WORKSPACE\\shots\\$1.png')" || true
}
# Use them, too. Nobody checks what comes out of that but those who look at the pictures.
hands() { powershell -ExecutionPolicy Bypass -File "$GITHUB_WORKSPACE\\hands.ps1" "$@" || true; }
# Programs that this shell starts would inherit that nobody is told if they crash.
start() { MSYS_NO_PATHCONV=1 python -c 'import ctypes, subprocess, sys; ctypes.windll.kernel32.SetErrorMode(0); subprocess.run(["cmd", "/c"] + sys.argv[1:])' "$@"; }
# What screen readers get to know, from the first argument on
spoken() { powershell -ExecutionPolicy Bypass -File "$GITHUB_WORKSPACE\\.github\\uia.ps1" "${@:2}" > shots/$1.txt 2>&1 || echo "== $1: $(tail -n 3 shots/$1.txt)"; }

prepare() {
  mkdir -p shots
  # Windows keeps what was in memory when one of them crashes. That is off on these computers.
  powershell -Command "
    \$all = 'HKLM:\\SOFTWARE\\Microsoft\\Windows\\Windows Error Reporting'
    Get-ItemProperty \$all
    Set-ItemProperty \$all Disabled 0; Set-ItemProperty \$all DontShowUI 1
    Remove-Item 'HKLM:\\SOFTWARE\\Policies\\Microsoft\\Windows\\Windows Error Reporting' -Recurse -ErrorAction SilentlyContinue
    New-Item \$all\\LocalDumps -Force | Out-Null
    Set-ItemProperty \$all\\LocalDumps DumpFolder '$(cygpath -w "$PWD")\\dumps'; Set-ItemProperty \$all\\LocalDumps DumpType 2 -Type DWord
    Set-Service WerSvc -StartupType Manual; Start-Service WerSvc; Get-Service WerSvc" || true
  mkdir -p dumps
}

# Each with what there is to try in it
apps() {
  local is_good=true
  for shown in "$@"; do
    name=${shown/\//-} app=${shown%%/*} page=${shown#"${shown%%/*}"}
    export RUST_LOG=info,byo_messages=trace; (cd target/native/winui/$app && start $app.cmd $page) > shots/$name.log 2>&1 < /dev/null
    for i in $(seq 40); do grep -q "is shown" shots/$name.log && break; sleep 1; done
    # What the picture has to have comes after that.
    sleep 6
    screen $name
    grep -q "is shown" shots/$name.log || is_good=false
    case $shown in
      gallery) hands 'press 843 241' 'press 829 446' 'picture gallery-1' 'press 25 52' 'picture gallery-2' 'keys {ESC}' 'press 815 395' 'picture gallery-3' 'keys {DOWN}{ENTER}' 'picture gallery-4' 'move 500 500' 'wheel -600' 'picture gallery-5' 'keys %v' 'picture gallery-6' 'keys {RIGHT}' 'picture gallery-7' 'keys {ESC}{ESC}'
        spoken gallery-spoken -Watch 3; spoken gallery-press -Press Buttons -Watch 3; hands 'picture gallery-8' ;;
      gallery/fields) spoken fields-spoken; hands 'press 750 188' 'keys ^aHello, world{!}' 'press 750 290' 'keys secret{TAB}' 'picture fields-1' 'press 840 609' 'picture fields-2' 'keys {ESC}' 'wait 500' 'press 803 658' 'picture fields-3' 'keys {ESC}' 'wait 500' 'right 760 190' 'picture fields-4' 'keys {ESC}' 'wait 500' 'press 840 609' 'wait 500' 'keys {ESC}' ;;
      gallery/dialogs) hands 'press 823 189' 'picture dialogs-1' 'keys {ESC}' 'wait 500' 'press 823 238' 'picture dialogs-2' 'keys {ESC}' 'wait 500' 'press 823 389' 'picture dialogs-3' 'keys {ESC}' 'wait 500' 'press 823 439' 'picture dialogs-4' 'keys {ESC}' 'wait 500' 'press 823 238' 'wait 500' 'press 877 15' 'picture dialogs-5' 'keys %{F4}' 'picture dialogs-6' 'keys {ESC}' 'wait 500' 'keys ^w' 'wait 1000' 'picture dialogs-7' ;;
      notes) hands 'keys ^n' 'wait 800' 'keys Hello{ENTER}This is text.' 'picture notes-1' 'right 530 185' 'wait 1000' 'picture notes-7' 'keys {ESC}' 'wait 500' 'press 25 52' 'picture notes-2' 'keys {ESC}' 'press 78 52' 'picture notes-3' 'keys {UP}{RIGHT}' 'picture notes-4' 'keys {ESC}{ESC}{ESC}' 'right 600 200' 'picture notes-5' 'keys {ESC}' 'press 412 84' 'picture notes-6' 'keys {ESC}'
        # Again and again, as some things only go wrong sometimes
        again() { all=(); for i in $(seq $1); do all+=('press 130 52' 'wait 300' 'keys {ESC}{ESC}' 'right 600 200' "${@:2}" 'keys {ESC}'); done; hands "${all[@]}"; }
        again 24 'wait 700'
        spoken notes-spoken -Watch 3 ;;
      gallery/buttons) hands 'keys {TAB}{TAB}{TAB}' 'picture buttons-1' 'press 840 15' 'picture buttons-2' ;;
      gallery/lists) hands 'press 400 300' 'keys {DOWN}{DOWN}' 'picture lists-1' 'down 400 15' 'move 380 30' 'move 360 60' 'up 340 80' 'picture lists-2' ;;
      calculator) hands 'keys 12{+}3' 'keys {ENTER}' 'picture calculator-1' ;;
    esac
    taskkill //F //IM byo-orchestrator.exe || true
    sleep 1
    echo "== $name"; tail -n 40 shots/$name.log
  done
  $is_good
}

# From right to left
arabic() {
  for app in gallery reminders; do
    (cd target/native/winui/$app && LC_ALL=ar_EG.UTF-8 start $app.cmd) > shots/arabic-$app.log 2>&1 < /dev/null
    sleep 15; screen arabic-$app
    hands 'press 995 52' 'wait 800' "picture arabic-$app-menu" 'keys {ESC}'
    taskkill //F //IM byo-orchestrator.exe || true
  done
}

# A picture that it takes itself
own() {
  (cd target/native/winui/gallery && BYO_HOST_SHOT="$(cygpath -w "$GITHUB_WORKSPACE/shots/own.png")" start gallery.cmd) > shots/own.log 2>&1 < /dev/null
  sleep 12; taskkill //F //IM byo-orchestrator.exe || true
}

dark() {
  reg add 'HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' //v AppsUseLightTheme //t REG_DWORD //d 0 //f
  (cd target/native/winui/gallery && cmd //c gallery.cmd) > shots/dark.log 2>&1 < /dev/null
  sleep 15
  screen dark
  hands 'press 25 52' 'picture dark-1' 'keys {ESC}' 'press 60 212' 'wait 500' 'picture dark-2' 'press 840 609' 'picture dark-3' 'keys {ESC}' 'wait 500' 'press 60 278' 'wait 500' 'press 823 238' 'picture dark-4' 'keys {ESC}' 'wait 500' 'press 823 439' 'picture dark-5'
  taskkill //F //IM byo-orchestrator.exe || true
  reg add 'HKCU\Software\Microsoft\Windows\CurrentVersion\Themes\Personalize' //v AppsUseLightTheme //t REG_DWORD //d 1 //f
}

large() {
  # Everything gets larger while it runs, as if the window went to another screen, and it starts like that.
  # Windows offers only as much as fits on the screen.
  powershell -Command "Set-DisplayResolution -Width 1920 -Height 1080 -Force" || true
  (cd target/native/winui/gallery && start gallery.cmd) > shots/larger.log 2>&1 < /dev/null
  sleep 15
  hands 'press 60 278' 'scale 1' 'picture large-1' 'scale 2' 'picture large-2' 'press 90 318' 'wait 500' 'picture large-3' 'scale 0' 'picture large-4'
  taskkill //F //IM byo-orchestrator.exe || true
  hands 'scale 2'
  (cd target/native/winui/notes && start notes.cmd) > shots/large.log 2>&1 < /dev/null
  sleep 15
  hands 'picture large' 'keys ^n' 'wait 800' 'keys Hello' 'win 190' 'wait 2500' 'picture emoji-1' 'keys {ENTER}' 'wait 500' 'keys {ESC}' 'wait 500' 'picture emoji-2' 'scale 0' 'press 302 52' 'picture full-1' 'keys {ESC}{F11}' 'wait 1500' 'picture full-2' 'keys {F11}' 'wait 1500' 'picture full-3'
  powershell -Command "Set-DisplayResolution -Width 1024 -Height 768 -Force" || true
  taskkill //F //IM byo-orchestrator.exe || true
}

crashes() {
  local is_good=true
  # They are started again right away, so nobody would notice.
  if grep "has crashed" shots/*.log; then is_good=false; fi
  ls -l dumps
  export _NT_SYMBOL_PATH='srv*C:\symbols*https://msdl.microsoft.com/download/symbols'
  for dump in $(ls dumps/*.dmp | head -n 2); do
    timeout 500 '/c/Program Files (x86)/Windows Kits/10/Debuggers/x64/cdb.exe' -z "$(cygpath -w "$dump")" -c '.exr -1; !analyze -v; ~*k 50; q' > "shots/$(basename "$dump").txt" 2>&1 < /dev/null || true
  done
  $is_good
}

# For a while, to see what stops the computer
state() {
  powershell -Command "Get-Date; (Get-CimInstance Win32_OperatingSystem) | Format-List FreePhysicalMemory, FreeVirtualMemory, NumberOfProcesses, LastBootUpTime; Get-Process | Sort-Object WorkingSet64 -Descending | Select-Object -First 15 Name, Id, HandleCount, WorkingSet64, CPU | Format-Table; Get-WinEvent -FilterHashtable @{LogName='System','Application'; Level=1,2,3; StartTime=(Get-Date).AddMinutes(-12)} -ErrorAction SilentlyContinue | Select-Object -First 40 | Format-Table -Wrap TimeCreated, ProviderName, Id, Message" > shots/state-$1.txt 2>&1 || true
}

"$@"
