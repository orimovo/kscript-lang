"""Every example on the home page is a file in site/examples, and each one runs here.

KSCRIPT names the compiler, as ci.yml does: then nothing is skipped. Without it,
target/debug/kscript is used, and without that these tests skip. The compiler needs
`--features host`. The libraries come from the catalogue that KSCRIPT_CATALOG names,
or from the kscript-libraries folder that KSCRIPT_LIBRARIES names.

A window and an HTTP request need a program beside the script. A stand-in takes its
place: it plays clicks for a window, and sends requests to a server on this computer
that has a saved answer. test_docs_site.py checks that the page shows these files.
"""
import html
from http.server import BaseHTTPRequestHandler, HTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
from tempfile import TemporaryDirectory
from threading import Thread, Timer
import unittest
from urllib.parse import urlencode, urljoin
from urllib.request import Request, urlopen

ROOT = Path(__file__).resolve().parents[1]
EXAMPLES = ROOT / "site/examples"
GRANTS = {"client": {"service": True}, "desktop": {"service": True}, "routes": {"listen": True}}

# Speaks the frames of a service provider: a length, then fields with a length each.
STANDIN = '''#!%s -I
import json, os, struct, sys, urllib.request
os.chdir(os.path.dirname(os.path.abspath(__file__)))
play = json.load(open("play"))
log = open("calls", "a")
def read():
    size = sys.stdin.buffer.read(4)
    if len(size) < 4: sys.exit()
    data = sys.stdin.buffer.read(struct.unpack("<I", size)[0])
    fields = []
    while data:
        n = struct.unpack("<I", data[:4])[0]
        fields.append(data[4:4 + n].decode()); data = data[4 + n:]
    return fields
def write(*fields):
    data = b"".join(struct.pack("<I", len(f.encode())) + f.encode() for f in ("", *fields))
    sys.stdout.buffer.write(struct.pack("<I", len(data)) + data); sys.stdout.buffer.flush()
while True:
    fields = read()
    log.write(json.dumps(fields) + "\\n"); log.flush()
    # A call that only reads names the operation after this word.
    if fields[0] == "read":
        del fields[0]
    if fields[0] == "http.request":
        method, url = fields[1:3]
        sent = urllib.request.Request(url, method=method, headers=dict(zip(fields[6::2], fields[7::2])))
        with urllib.request.urlopen(sent, timeout=5) as reply:
            write(str(reply.status), reply.read().decode())
    elif fields[0] == "window.next":
        write(json.dumps(play["events"].pop(0) if play["events"] else {"n": 0, "kind": "closed"}))
    else:
        write()
'''


def compiler():
    if named := os.environ.get("KSCRIPT"):
        return Path(named).resolve(strict=True)
    for candidate in (ROOT / "target/debug/kscript", ROOT / "target/release/kscript"):
        if candidate.is_file():
            return candidate
    return None


def libraries():
    """The text of each library file, by path, or None when there is no copy at hand."""
    folder, catalogue = os.environ.get("KSCRIPT_LIBRARIES"), os.environ.get("KSCRIPT_CATALOG")
    if folder:
        return {path.relative_to(folder).as_posix(): path.read_text(encoding="utf-8") for path in Path(folder).rglob("*")
                if path.suffix in (".kscript", ".json") and "tests" not in path.parts}
    return json.loads(Path(catalogue).read_text(encoding="utf-8"))["files"] if catalogue else None


def needed(files, sources):
    """The libraries that these sources import, and what those import."""
    found, waiting = set(), {name for text in sources for name in re.findall(r'"kscript/([\w-]+)"', text)}
    while waiting:
        name = waiting.pop()
        found.add(name)
        manifest = files.get(f"kscript-{name}/kscript.json")
        if manifest is None:
            raise AssertionError(f"The library catalogue has no kscript/{name}. catalogue.json may need a newer one.")
        waiting |= {need.partition("/")[2] for need in json.loads(manifest).get("dependencies", {})} - found
    return found


class Examples(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.cli, cls.files = compiler(), libraries()
        if (cls.cli is None or cls.files is None) and "KSCRIPT" not in os.environ:
            raise unittest.SkipTest("no compiler built, or no libraries named")

    def setUp(self):
        temp = TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name).resolve()

    def project(self, *names):
        """A project with these examples and the libraries they import."""
        sources = {name: (EXAMPLES / name).read_text(encoding="utf-8") for name in names}
        packages = needed(self.files, sources.values())
        # Newer window libraries need no service. The compiler starts their program.
        self.windows = "desktop" in packages and "service" not in needed(self.files, ['"kscript/desktop"'])
        grants = {name: right for name, right in GRANTS.items() if name != "desktop" or not self.windows}
        for path, text in self.files.items():
            if path.partition("/")[0].removeprefix("kscript-") in packages:
                (self.folder / path).parent.mkdir(parents=True, exist_ok=True)
                (self.folder / path).write_bytes(text.encode("utf-8"))
        for name, text in sources.items():
            (self.folder / name).write_text(text, encoding="utf-8")
        (self.folder / "kscript.json").write_text(json.dumps({"schemaVersion": 1, "dependencies": {
            f"kscript/{name}": {"path": f"kscript-{name}", **grants.get(name, {})} for name in sorted(packages)}}), encoding="utf-8")
        self.lock(names[0])

    def lock(self, name):
        """The lock belongs to one entry script, so each one starts without the last."""
        (self.folder / "kscript.lock").unlink(missing_ok=True)
        self.kscript("lock", name)

    def kscript(self, *words, stdin=""):
        done = subprocess.run([str(self.cli), *map(str, words)], cwd=self.folder, input=stdin, capture_output=True,
                              encoding="utf-8", timeout=60, env=dict(os.environ, KSCRIPT_HOME=str(self.folder / "home")))
        self.assertEqual(done.returncode, 0, done.stdout + done.stderr)
        self.asked = done.stderr
        return done.stdout

    def run_with(self, name, events=()):
        """Runs an example beside the stand-in and returns what it printed and the calls it made."""
        beside = self.folder / "beside"
        beside.mkdir()
        program = beside / "stand-in"
        program.write_text(STANDIN % sys.executable, encoding="utf-8")
        program.chmod(0o700)
        (beside / "play").write_text(json.dumps({"events": list(events)}), encoding="utf-8")
        # macOS can hold a new program for seconds before its first start.
        subprocess.run([program], stdin=subprocess.DEVNULL, check=True, timeout=60)
        out = self.kscript(name, "--service", f"desktop={program}" if self.windows else program)
        return out, [json.loads(line) for line in (beside / "calls").read_text(encoding="utf-8").splitlines()]

    def serve(self, name, *grants):
        """Serves an example on a free port and returns its address."""
        server = subprocess.Popen([str(self.cli), "serve", name, "--port", "0", *grants], cwd=self.folder, stdout=subprocess.PIPE,
                                  stderr=subprocess.STDOUT, encoding="utf-8", env=dict(os.environ, KSCRIPT_HOME=str(self.folder / "home")))

        def stop():
            server.kill()
            server.communicate()
        self.addCleanup(stop)
        # Ends the wait below when the address never comes.
        late = Timer(30, server.kill)
        late.start()
        self.addCleanup(late.cancel)
        for line in server.stdout:
            if found := re.search(r"127\.0\.0\.1:(\d+)", line):
                return f"http://127.0.0.1:{found[1]}/"
        self.fail("the server did not start")

    def live(self):
        """False with a pinned kscript/component from before components kept their own state."""
        return "export fn begin(" in self.files["kscript-component/src/index.kscript"]

    def test_every_example_compiles(self):
        names = sorted(path.name for path in EXAMPLES.glob("*.kscript") if self.live() or "todos" not in path.name)
        self.project(*names)
        for name in names:
            with self.subTest(example=name):
                self.lock(name)
                self.assertEqual(json.loads(self.kscript("check", name, "--json"))["result"]["diagnostics"], [])

    def test_hello_asks_and_prints_the_lines_beside_it(self):
        home = (ROOT / "site/_components/home.kscript").read_text(encoding="utf-8")
        shown = json.loads(re.search(r'render\("hello\.kscript", (\[.*?\])', home)[1])
        question, answer = shown[0].rsplit(" ", 1)
        self.project("hello.kscript")
        printed = self.kscript("hello.kscript", stdin=f"  {answer} \n")
        self.assertEqual((self.asked.strip(), printed.strip()), (question, shown[1]))
        self.assertIn("!", self.kscript("hello.kscript", stdin="\n"))

    def test_big_files_takes_a_folder_and_sorts_by_size(self):
        self.project("big-files.kscript")
        home = self.folder / "person"
        for name, size in {"Downloads/small.txt": 999_999, "Downloads/zip/b.zip": 1_300_000,
                           "Downloads/films/2024/a.mov": 2_460_000, "Work/c.pdf": 1_100_000, "Empty/d.txt": 10}.items():
            (home / name).parent.mkdir(parents=True, exist_ok=True)
            with (home / name).open("wb") as file:
                file.truncate(size)
        def listed(*words):
            return re.findall(r"([\w.]+)\s+([\d.]+) MB", self.kscript("big-files.kscript", *words, "--read", home))
        self.assertEqual(listed(), [("a.mov", "2.5"), ("b.zip", "1.3")])
        self.assertEqual(listed("Work"), [("c.pdf", "1.1")])
        none = self.kscript("big-files.kscript", "Empty", "--read", home)
        self.assertIn("Empty", none)
        self.assertNotIn("d.txt", none)

    def test_stars_reads_a_saved_answer(self):
        asked = []

        class Saved(BaseHTTPRequestHandler):
            def do_GET(self):
                asked.append((self.path, self.headers["User-Agent"]))
                body = json.dumps({"id": 1, "name": "saved", "stargazers_count": 321, "owner": {"login": "someone"}}).encode()
                self.send_response(200)
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)

            def log_message(self, *_):
                pass

        server = HTTPServer(("127.0.0.1", 0), Saved)
        Thread(target=server.serve_forever, daemon=True).start()
        self.addCleanup(server.server_close)
        self.addCleanup(server.shutdown)
        self.project("stars.kscript")
        path = self.folder / "stars.kscript"
        text = path.read_text(encoding="utf-8")
        self.assertIn('"https://api.github.com/', text)
        path.write_text(text.replace("https://api.github.com/", f"http://127.0.0.1:{server.server_port}/"), encoding="utf-8")
        self.lock("stars.kscript")
        printed, _ = self.run_with("stars.kscript")
        self.assertIn("saved", printed)
        self.assertIn("321", printed)
        self.assertEqual([path for path, _ in asked], ["/repos/orimovo/kscript"])
        # GitHub refuses a request without a name.
        self.assertTrue(asked[0][1])

    def test_todos_adds_an_item_and_counts_it(self):
        if not self.live():
            self.skipTest("the pinned kscript/component is older")
        self.project("todos-page.kscript", "todos.kscript")
        address = self.serve("todos-page.kscript")
        page = urlopen(address, timeout=10).read().decode()

        def add(task):
            """What the browser sends without its script: the form that the page wrote."""
            tags = re.findall(r'<input [^>]*type="hidden"[^>]*>', page)
            fields = [[html.unescape(re.search(rf' {key}="([^"]*)"', tag)[1]) for key in ("name", "value")] for tag in tags]
            target = re.search(r'<form [^>]*action="([^"]*)"', page)
            url = urljoin(address, html.unescape(target[1]) if target else "")
            sent = Request(url, urlencode({**dict(fields), "task": task}).encode(), {"Origin": address.rstrip("/")})
            return urlopen(sent, timeout=10).read().decode()

        items = lambda: re.findall(r"<li>(.*?)</li>", page)
        count = lambda: int(re.search(r"<p>(\d+) ", page)[1])
        self.assertEqual((len(items()), count()), (1, 0))
        page = add("Buy <milk>")
        page = add("Tea")
        self.assertEqual((items(), count()), (["Buy &lt;milk&gt;", "Tea"], 2))
        # The browser asks for a text before it sends the form.
        self.assertRegex(page, r'<input (?=[^>]*name="task")[^>]* required')

    def drawn(self, calls):
        """What the window showed: the tree of each time it was opened or drawn."""
        return [json.dumps(call) for call in calls if call[0] in ("window.open", "window.draw")]

    def press(self, position, count, label):
        return {"n": 1, "kind": "click", "path": [{"at": 0, "of": 1, "kind": "column", "text": ""},
                                                  {"at": position, "of": count, "kind": "button", "text": label}]}

    def test_the_counter_window_adds_one(self):
        self.project("counter.kscript")
        press = self.press(1, 2, "Add one")
        _, calls = self.run_with("counter.kscript", [press, {**press, "n": 2}])
        shown = [re.findall(r'\\"text\\":\\"(\d+)\\"', tree) for tree in self.drawn(calls)]
        self.assertEqual(shown, [["0"], ["1"], ["2"]])

    def test_the_recipe_card_draws_on_three_screens(self):
        steps = re.findall(r'"([^"]+)"', re.search(r"steps: \[(.*?)\]", (EXAMPLES / "print.kscript").read_text(encoding="utf-8"))[1])
        self.assertEqual(len(steps), 3)
        self.project("print.kscript", "window.kscript", "page.kscript", "recipe-card.kscript")

        printed = self.kscript("print.kscript")
        self.lock("page.kscript")
        page = urlopen(self.serve("page.kscript"), timeout=10).read().decode()
        self.assertIn("<details open", page)
        self.lock("window.kscript")
        _, calls = self.run_with("window.kscript", [self.press(1, 3, "Method")])
        opened, closed = self.drawn(calls)
        for step in steps:
            self.assertIn(step, printed)
            self.assertIn(f"<li>{step}</li>", page)
            self.assertIn(step, opened)
            # The button hides the method.
            self.assertNotIn(step, closed)

    def test_the_test_passes(self):
        self.project("greeting.test.kscript")
        result = json.loads(self.kscript("test", "greeting.test.kscript", "--json"))["result"]
        self.assertEqual((result["passed"], result["failed"]), (1, 0))


if __name__ == "__main__":
    unittest.main()
