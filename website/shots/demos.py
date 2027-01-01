"""Small programs for pictures of one thing. They print the protocol like any other app, and then wait:  python3 demos.py <name>"""
import sys, time


def send(text):
    sys.stdout.write(f"\x1b_B{text}\x1b\\")
    sys.stdout.flush()


PAGE = 'class="w-full h-full flex-col items-center justify-center {} bg-surface rounded-b-concentric overflow-clip"'


def counter():
    send(f"""+app-window main title="Counter" width=280 height=160 {{
      +view page {PAGE.format("gap-4")} {{
        +text count content="3" class="text-4xl font-bold text-fg"
        +button add label="Add One" variant=primary }} }}""")


def card():
    send(f"""+app-window main title="Backups" width=400 height=150 {{ +view page {PAGE.format("p-5")} {{
      +view card class="w-full flex-row items-center gap-3 p-4 rounded-card bg-raised border border-line" {{
        +view dot class="w-3 h-3 rounded-full bg-success"
        +view words class="flex-1 min-w-0 flex-col" {{
          +text title content="Backup complete" class="font-semibold text-fg truncate"
          +text when content="2 minutes ago" class="text-sm text-fg-muted"
        }}
        +button show label="Show" }} }} }}""")


def icons():
    apps = "explorer photos mailbox agenda notes maps address-book calculator terminal paint player podcasts".split()
    rows = ""
    for theme in ("Nudge", "NudgeFlat"):
        rows += f'+view r{theme} class="flex-row gap-6" {{' + "".join(
            f'+icon i{theme}{a} name="app:byo-{a}" size=72 icon-theme={theme}' + "\n" for a in apps) + "}\n"
    marks = "house gearshape magnifyingglass paperplane trash heart bell folder camera lock cloud star bookmark mic printer".split()
    for theme in ("Nudge", "NudgeFlat", "NudgeMonochrome"):
        rows += f'+view s{theme} class="flex-row gap-8" {{' + "".join(
            f'+icon s{theme}{m} name="sf:{m}.fill sf:{m}" size=44 symbol-theme={theme} class="text-white"' + "\n" for m in marks) + "}\n"
    for i, line in enumerate(("🎈🥳🦆🐙🦊🌵🍕🥐🎸🚲🛸", "😀😂🥹😎🤖👾🫠🤓😴🤯🥶")):
        rows += f'+view e{i} class="flex-row gap-8" {{' + "".join(f'+text e{i}-{n} content="{c}" class="text-[56px]"' + "\n" for n, c in enumerate(line)) + "}\n"
    send(f'+view all class="w-full h-full bg-black flex-col items-center justify-center gap-7" order=2000 {{ {rows} }}')


def scripts():
    lines = [
        ("Português", "Faça o seu próprio sistema.", ""), ("العربية", "اصنع نظامك الخاص باستخدام BYO/OS 0.1 اليوم.", "rtl"), ("日本語", "自分だけのシステムを作ろう。", ""),
        ("हिन्दी", "अपना खुद का सिस्टम बनाइए।", ""), ("עברית", "בנו מערכת משלכם, עם 50 יישומים.", "rtl"), ("한국어", "나만의 시스템을 만들어 보세요.", ""),
        ("ไทย", "สร้างระบบของคุณเอง", ""), ("Ελληνικά", "Φτιάξτε το δικό σας σύστημα.", ""), ("中文", "打造你自己的系统。", ""), ("ქართული", "ააწყვეთ საკუთარი სისტემა.", ""),
    ]
    rows = "".join(f"""+view l{i} class="flex-row items-center gap-5 py-[9px] border-b border-line {'flex-row-reverse' if way else ''}" {{
        +text n{i} content="{name}" class="w-[90px] shrink-0 text-sm text-fg-muted {'text-right' if way else ''}"
        +text t{i} content="{text}" class="flex-1 min-w-0 text-2xl text-fg {'text-right' if way else ''}" }}""" for i, (name, text, way) in enumerate(lines))
    send(f'+app-window main title="Build Your Own" width=760 height=540 {{ +view page class="w-full h-full flex-col justify-center px-8 py-3 bg-surface rounded-b-concentric overflow-clip" {{ {rows} }} }}')


def layers():
    """Three planes in space, with our letters: one that glows, one of metal and one of glass"""
    def plane(name, more, view, inside):
        return f'+layer {name} {more} {{ +view {name}-v class="flex-col items-center justify-center w-full h-full {view}" {{ {inside} }} }}\n'
    letter = lambda n, c, color: f'+text {n}-t content="{c}" class="text-[190px] font-black {color}"'
    out = '+window scene {\n'
    for i, (n, c, color, line) in enumerate((("b", "B", "text-[#00ff00]", "#00ff00"), ("y", "Y", "text-[#ff3366]", "#ff3366"), ("o", "O", "text-[#ffcc00]", "#ffcc00"))):
        out += plane(n, f'width=300 height=360 order={i + 1} translate-x={(i - 1) * 300} translate-y={(0, 14, -6)[i]} translate-z={(0, 70, 0)[i]} rotate-y={(26, 0, -26)[i]} unlit=true alpha-mode=blend cull-mode=none format=rgba16float class="emissive-200"',
                     f"bg-[{line}14] rounded-3xl border-2 border-[{line}]", letter(n, c, color))
    send(out + "}")


globals()[sys.argv[1]]()
while True:
    time.sleep(60)
