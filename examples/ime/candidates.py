"""A list of candidates at the caret, for the input methods in this directory."""

from byo import quote, send


class Candidates:
    """Ask `text-context` for the caret, and `measure` for where it is.

    Pass all responses to `respond`. Nothing depends on the answers, so one can
    go on typing meanwhile.
    """

    def __init__(self):
        self.items = []
        self.selected = None
        self.position = None
        self.seq = 0

    def show(self, items, selected, target, seat):
        if not self.items:
            self.position = None
            self.target = target
            send(f"?text-context {self.seq} {target} seat={seat}")
            self.seq += 1
        self.items, self.selected = items, selected
        self.draw()

    def hide(self):
        if self.items and self.position:
            send("-view candidates")
        self.items = []

    def respond(self, response):
        if response.kind == "text-context":
            # Some apps don't say where the caret is. Then show it at the bottom of them.
            self.at_caret = bool(response["caret"])
            index = f" index={response['caret-index']}" if response["caret-index"] else ""
            send(f"?measure {response.seq} {response['caret'] or self.target}{index}")
        elif response.kind == "measure" and response["x"]:
            bottom = float(response["y"]) + float(response["height"])
            below = 8 if self.at_caret else -56
            self.position = (float(response["x"]) + 8, bottom + below)
            self.draw()

    def draw(self):
        if not self.items or not self.position:
            return
        x, y = self.position
        items = ""
        for i, item in enumerate(self.items):
            color = "bg-blue-600" if i == self.selected else ""
            items += f"""
                +view c{i} events=click class="flex gap-2 px-2 py-1 rounded {color}" {{
                    +text c{i}-number content={i + 1} class="text-xs text-zinc-400"
                    +text c{i}-text content={quote(item)} class="text-base text-white"
                }}"""
        send(
            "-view candidates",
            f"""+view candidates left={x:.0f} top={y:.0f} order=1500000
                class="absolute flex gap-1 p-1 rounded-lg border border-zinc-600 bg-zinc-800"
            {{ {items} }}""",
        )
