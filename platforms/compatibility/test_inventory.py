import re
import tempfile
import unittest
from pathlib import Path

import inventory


class InventoryTests(unittest.TestCase):
    def test_web_coverage_documents_every_used_daemon_kind(self):
        data = inventory.inventory()
        used = {name for app in data["apps"].values()
                for name in app["evidence"].get("objects", {})
                if name in data["providers"]}
        coverage = inventory.ROOT / "platforms/web/COVERAGE.md"
        rows = coverage.read_text(encoding="utf-8").splitlines()
        documented = [name for row in rows if row.startswith("| ")
                      for name in re.findall(r"`([a-z0-9-]+)`", row.split("|")[1])]
        self.assertCountEqual(documented, used)

    def test_service_registrations(self):
        kinds = inventory.providers()
        self.assertEqual(kinds["select"], "controls")
        self.assertEqual(kinds["text-field"], "text")
        self.assertEqual(kinds["file-dialog"], "files")
        self.assertEqual(kinds["media-view"], "media")
        self.assertEqual(kinds["window-sample"], "windows")

    def test_calls_and_offsets(self):
        text = '''
const TOOL: &str = "example-cli";
page.put_with(
    "select", "mode", &props, |_| ());
Alert::new("Question");
em.observe_many(&["screen,appearance", "notifications"]);
em.request("paste", seq, target, &props);
self.ask("events", &props, Asked::Events);
em.request(kind, seq, target, &props);
page.message("focus", id, &props);
Command::new(TOOL);
Command::new(variable);
'''
        found = {(group, name): n for group, name, n in inventory.scan(text, {"select"})}
        self.assertEqual(found["objects", "select"], text.index(".put_with"))
        self.assertIn(("objects", "alert"), found)
        for token in ["screen", "appearance", "notifications"]:
            self.assertIn(("observes", token), found)
        self.assertIn(("request", "paste"), found)
        self.assertIn(("request", inventory.DYNAMIC), found)
        self.assertIn(("ask", "events"), found)
        self.assertIn(("message", "focus"), found)
        self.assertIn(("tools", "example-cli"), found)
        self.assertIn(("tools", inventory.DYNAMIC), found)

    def test_comments_and_test_modules_do_not_inflate_counts(self):
        text = '''// page.put("select", "id", &props);
#[cfg(test)]
mod tests {
    fn demo() { page.put("select", "demo", &props); }
}
page.put("switch", "id", &props);
'''
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "app.rs"
            path.write_text(text, encoding="utf-8")
            cleaned = inventory.source(path)
            hits = list(inventory.scan(cleaned, {"switch", "select"}))
            self.assertEqual(hits, [("objects", "switch", cleaned.index(".put"))])
            self.assertEqual(cleaned.count("\n"), text.count("\n"))

    def test_per_app_evidence(self):
        details = inventory.inventory("editor")["apps"]["editor"]["evidence"]
        self.assertIn("file-dialog", details["objects"])
        self.assertIn("tab-view", details["objects"])
        self.assertIn("paste", details["request"])
        for entries in details.values():
            for location in entries.values():
                source, line = location.rsplit("#L", 1)
                lines = (inventory.ROOT / source).read_text(encoding="utf-8").splitlines()
                self.assertTrue(lines[int(line) - 1].strip())


if __name__ == "__main__":
    unittest.main()
