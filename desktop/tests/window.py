"""In-process GPUI driver for the debug native-test build, never the owner."""

import json
import select
import subprocess

from offline import DESKTOP, until

BINARY = DESKTOP / "debug" / "shallowthought-desktop"


class Window:
    def __init__(self, lab, appearance="light", *, foreground=False):
        self.lab = lab
        self.appearance = appearance
        self.foreground = foreground
        env = dict(lab.env, GPUI_KIT_DRIVER="stdin", THO_TEST_APPEARANCE=appearance)
        if foreground:
            env["GPUI_KIT_DRIVER_FOREGROUND"] = "1"
        self.process = subprocess.Popen(
            [BINARY], env=env, cwd=lab.checkout, text=True, encoding="utf-8",
            stdin=subprocess.PIPE, stdout=subprocess.PIPE,
        )

    def __enter__(self):
        try:
            windows = self.send("windows")["windows"]
            assert len(windows) == 1 and windows[0]["title"] == "Shallow Thought", windows
            self.require_visible("Shallow Thought")
            return self
        except BaseException:
            self.process.kill()
            self.process.wait()
            raise

    def __exit__(self, exc_type, *_):
        try:
            if self.process.poll() is None:
                self.send("quit")
            code = self.process.wait(timeout=8)
            if exc_type is None:
                assert code == 0, code
        finally:
            if self.process.poll() is None:
                self.process.kill()
                self.process.wait()
            self.process.stdin.close()
            self.process.stdout.close()

    def send(self, command):
        self.process.stdin.write(command + "\n")
        self.process.stdin.flush()
        ready, _, _ = select.select([self.process.stdout], [], [], 20)
        assert ready, f"timeout on {command}"
        raw = self.process.stdout.readline()
        assert raw, f"window closed during {command}"
        reply = json.loads(raw)
        assert reply["ok"], (command, reply)
        return reply

    def close(self):
        # The native close may complete before the driver's acknowledgement.
        self.process.stdin.write("key secondary-w\n")
        self.process.stdin.flush()
        assert self.process.wait(timeout=12) == 0

    def find(self, key):
        self.send("frame")
        elements = self.send("find " + key)["elements"]
        assert len(elements) <= 1, elements
        return elements[0] if elements else {}

    def element(self, name):
        return self.find(f"id:{name}")

    def require_visible(self, title):
        if self.foreground:
            until(lambda: any(w["visible"] and w["title"] == title
                              for w in self.send("windows")["windows"]))

    def settings(self, action="click id:settings"):
        self.send(action)
        until(lambda: len(self.send("windows")["windows"]) == 2)
        self.send("target Settings")
        windows = self.send("windows")["windows"]
        [child] = [item for item in windows if item["target"]]
        assert child["title"] == "Settings"
        self.require_visible("Settings")
        until(lambda: self.field("Executable") or self.element("settings-error"))
        return child

    def composer(self):
        self.send('target "Shallow Thought"')

    def leave(self, action="click id:save-settings"):
        if action == "click id:save-settings":
            until(lambda: self.enabled("save-settings"))
        self.send(action)
        until(lambda: len(self.send("windows")["windows"]) == 1)
        self.composer()
        self.require_visible("Shallow Thought")
        until(lambda: self.element("save-status").get("label") != "Saving locally…")

    def field(self, label):
        return self.find(f'label:"{label}"')

    def replace(self, label, value):
        self.send(f'click label:"{label}"')
        self.send("key secondary-a")
        self.type(value)
        assert self.field(label)["value"] == value

    def enabled(self, name):
        item = self.element(name)
        return item and not item["disabled"]

    def editor(self):
        return self.find('label:"Research question"')

    def type(self, text):
        self.send("type " + json.dumps(text, ensure_ascii=False))

    def saved(self):
        until(lambda: self.element("save-status").get("label") == "✓  Saved locally")

    def ready(self):
        self.saved()
        start = self.element("start")
        assert start["visible"] and not start["disabled"], (start, self.element("notice"))

    def disclosure(self):
        fields = {}
        pages = 0
        for title in ("Exact brief", "Planner instructions", "Reviewer instructions",
                      "Grant", "Request ID", "Exact planner input",
                      "Planner response schema", "Reviewer response schema"):
            while not (field := self.find(f'label:"{title}"'))["visible"]:
                assert pages < 32, title
                self.send("key pagedown")
                pages += 1
            fields[title] = field["value"]
        self.send("key" + " pageup" * pages)
        return fields

    def phase(self, expected):
        def matches():
            status = self.element("phase").get("label")
            if status == expected:
                return True
            if status and status not in ("Request saved", "Planning in progress",
                                         "Plan saved", "Review in progress"):
                raise AssertionError((status, self.element("explanation")))
            if notice := self.element("notice"):
                raise AssertionError(notice)
        until(matches)

    def capture(self, folder, name):
        if folder is not None:
            self.send("move 10 10")
            # The embedded artwork is decoded on the background executor.
            self.send("wait 1500" if name == "first-launch" else "wait 400")
            self.send("frame 2")
            path = folder / f"{self.appearance}-{name}.png"
            self.send("screenshot " + json.dumps(str(path)))
            assert path.stat().st_size > 1000
            [viewport] = [v for v in self.send("windows")["windows"] if v["target"]]
            print(f"{path.name} at {viewport['width']:g} × {viewport['height']:g} points")
