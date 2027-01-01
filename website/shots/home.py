"""What is in the home folder of the demo: notes, files, dates and so on, all made up."""
import json, os, shutil, time
from datetime import date, timedelta
from pathlib import Path
from photos import ORDER

NOTES = {
    "Balloons for Saturday.md": "# Balloons for Saturday\n\nFor the garden. Mia brings the helium.\n\n- Order the letters\n- Find the pump\n- String, the thin one\n- Ask Ben for a ladder\n\nThey need a day to settle, so fill them on **Friday**, and not all the way.\n\n> Foil shrinks in the cold. Keep them inside overnight.\n",
    "Bread.md": "# Bread\n\n500 g of flour, 350 g of water, 10 g of salt, and a spoon of starter. Mix it in the evening, fold it twice, bake it at 250° the next day.\n",
    "Things to Build.md": "# Things to Build\n\n1. A dock that is a shelf\n2. A theme with the colors of the kitchen\n3. Something for the old e-ink panel: weather, the next train, one photo a day\n",
    "Books.md": "# Books\n\n- *The Left Hand of Darkness*\n- *The Design of Everyday Things*\n- *Invisible Cities*\n",
    "Work/Workshop.md": "# Workshop\n\nBring a program in any language that can print. We’ll give it a window together.\n",
    "Work/Questions.md": "# Questions\n\n- What does it look like with 16 colors?\n- And over SSH?\n",
}
DOCUMENTS = {
    "Invitation.md": "# You are invited\n\nSaturday at 7, in the garden. Bring your own.\n",
    "Budget.csv": "What,Cost\nBalloons,24\nString,3\nPump,12\n",
    "Letter.txt": "Dear Ben,\n\nthank you for the ladder.\n\nAna\n",
    "counter/counter.py": "import sys\n\n\ndef send(commands):\n    sys.stdout.write(\"\\x1b_B\" + commands + \"\\x1b\\\\\")\n    sys.stdout.flush()\n",
    "counter/README.md": "# Counter\n\nA window with a button that counts.\n",
}
EVENTS = [(0, "10:00", 60, "Design review", "Room 2"), (0, "13:00", 60, "Lunch with Ben", "Harbor"), (1, "09:30", 45, "Dentist", ""), (2, "18:00", 90, "Climbing", "The Wall"),
          (3, "11:00", 60, "Workshop", "Library"), (4, "16:00", 60, "Fill the balloons", ""), (5, "19:00", 240, "Party in the garden", "Home"), (8, "10:00", 60, "Planning", ""),
          (10, "15:00", 30, "Call with Mia", ""), (12, "08:15", 180, "Train to Porto", ""), (-3, "12:00", 60, "Market", ""), (-6, "19:30", 120, "Concert", "")]


def words(language):
    """The same in another language, from words/<language>.json. What isn't there is in English."""
    path = Path(__file__).parent / "words" / f"{language}.json"
    return json.loads(path.read_text()) if path.exists() else {}


def make(home: Path, photos: Path, language="en"):
    other = words(language)
    notes, documents = other.get("notes", NOTES), {**other.get("documents", DOCUMENTS), **{k: v for k, v in DOCUMENTS.items() if "/" in k}}
    say = lambda text: other.get("events", {}).get(text, text)
    data = home / ".local/share"
    for folder, files in ((data / "byo-os/notes", notes), (home / "Documents", documents)):
        for i, (name, text) in enumerate(files.items()):
            path = folder / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
            then = time.time() - i * 26 * 3600 - 300
            os.utime(path, (then, then))
    (home / "Pictures").mkdir(parents=True, exist_ok=True)
    for i, photo in enumerate(photos / f"{name}.jpg" for name in ORDER):
        shutil.copy(photo, home / "Pictures" / photo.name)
        then = time.time() - i * 3 * 86400 - 7200
        os.utime(home / "Pictures" / photo.name, (then, then))
    for name, label, color, every in (("home", "Home", "#34a853", 2), ("work", "Work", "#3478f6", 1)):
        folder = data / "calendars" / name
        folder.mkdir(parents=True, exist_ok=True)
        (folder / "displayname").write_text(say(label))
        (folder / "color").write_text(color)
        for i, (day, at, long, title, place) in enumerate(EVENTS):
            if i % 2 != every % 2:
                continue
            when = date.today() + timedelta(days=day)
            start = f"{when:%Y%m%d}T{at.replace(':', '')}00"
            (folder / f"demo-{i}.ics").write_text("\r\n".join([
                "BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:demo", "BEGIN:VEVENT", f"UID:demo-{i}", f"DTSTAMP:{start}Z", f"DTSTART:{start}", f"DURATION:PT{long}M",
                f"SUMMARY:{say(title)}", *([f"LOCATION:{say(place)}"] if place else []), "END:VEVENT", "END:VCALENDAR", ""]))
    return home
