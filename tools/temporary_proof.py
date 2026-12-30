import http.server, os, subprocess, threading

root = os.environ["SystemRoot"]
curl = root + r"\System32\curl.exe"


class Hello(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"hello")


server = http.server.HTTPServer(("127.0.0.1", 0), Hello)
threading.Thread(target=server.serve_forever, daemon=True).start()
port = server.server_port
targets = ["https://raw.githubusercontent.com/orimovo/kscript-libraries/refs/heads/release/newest/kscript-newest-v1",
           f"http://localhost:{port}/", f"http://127.0.0.1:{port}/"]
needed = {"nothing": {}, "SystemRoot": {"SystemRoot": root}}
for label, env in needed.items():
    for url in targets:
        done = subprocess.run([curl, "-q", "-sS", "-o", "NUL", "--max-time", "20", url], env=env, cwd=root,
                              capture_output=True, text=True)
        print(f"PROOF env={label} url={url.split('/')[2]} exit={done.returncode} stderr={done.stderr.strip()!r}", flush=True)
