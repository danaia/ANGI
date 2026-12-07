"""Serve scoped static previews and check them at desktop and mobile sizes."""
from functools import partial
from http.server import SimpleHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
from threading import Thread
import time
from urllib.parse import quote
from urllib.request import urlopen

import web_smoke

VIEWPORTS = ((1536, 1024, False), (390, 844, True))


class StaticBundle(SimpleHTTPRequestHandler):
    def translate_path(self, path):
        candidate = Path(super().translate_path(path)).resolve()
        if candidate.is_dir():
            candidate = (candidate / "index.html").resolve()
        if candidate.is_file() and candidate.is_relative_to(self.directory) and not any(
            part.startswith(".") for part in candidate.relative_to(self.directory).parts
        ):
            return str(candidate)
        raise PermissionError(path)

    def send_head(self):
        try:
            return super().send_head()
        except PermissionError:
            self.send_error(404)
            return None

    def log_message(self, *_arguments):
        pass


def chromium():
    from app_store import Store
    provisioned = Store().bin / "chromium"
    return os.environ.get("AGX_SWARM_CHROMIUM") or shutil.which("chromium") or shutil.which("chromium-browser") or (
        str(provisioned) if os.access(provisioned, os.X_OK) else None
    )


class DevTools:
    def __init__(self, socket):
        from websocket import WebSocketException

        self.socket = socket
        self.socket_error = WebSocketException
        self.sequence = 0
        self.errors = []

    def call(self, method, **params):
        self.sequence += 1
        self.socket.send(json.dumps({"id": self.sequence, "method": method, "params": params}))
        deadline = time.monotonic() + 5
        while time.monotonic() < deadline:
            try:
                message = json.loads(self.socket.recv())
            except self.socket_error as error:
                raise RuntimeError(f"Chromium DevTools {method}: {error}") from error
            if message.get("method") == "Runtime.exceptionThrown":
                details = message["params"]["exceptionDetails"]
                self.errors.append(details.get("exception", {}).get("description") or details.get("text", "JavaScript error"))
            if message.get("id") == self.sequence:
                if "error" in message:
                    raise RuntimeError(message["error"]["message"])
                return message["result"]
        raise TimeoutError(f"Chromium did not answer {method}.")


def inspect(client, url, viewport, expected, script):
    width, height, mobile = viewport
    client.call("Emulation.setDeviceMetricsOverride", width=width, height=height,
                deviceScaleFactor=1, mobile=mobile)
    client.call("Emulation.setTouchEmulationEnabled", enabled=mobile)
    previous_document = client.call("Runtime.evaluate", expression="performance.timeOrigin", returnByValue=True)
    previous_origin = previous_document.get("result", {}).get("value")
    client.errors.clear()
    result = client.call("Page.navigate", url=url)
    if result.get("errorText"):
        raise RuntimeError(result["errorText"])
    expression = """JSON.stringify({
        ready: document.readyState === 'complete' && performance.timeOrigin !== %s,
        text: document.body?.innerText.trim() ?? '',
        canvas: Boolean(document.querySelector('canvas')),
        width: document.documentElement.scrollWidth
    })""" % json.dumps(previous_origin)
    deadline = time.monotonic() + 7
    missing = list(expected)
    while time.monotonic() < deadline:
        probe = client.call("Runtime.evaluate", expression=expression, returnByValue=True)
        if value := probe.get("result", {}).get("value"):
            page = json.loads(value)
            if page["ready"]:
                if client.errors:
                    raise RuntimeError(client.errors[0][:500])
                missing = [text for text in expected if text not in page["text"]]
                if (page["text"] or page["canvas"]) and not missing:
                    break
        time.sleep(.1)
    else:
        if missing:
            raise RuntimeError(f"Expected visible text missing: {', '.join(missing)}")
        raise RuntimeError("The preview did not finish rendering any content.")
    if page["width"] > width:
        raise RuntimeError(f"Horizontal overflow: content is {page['width']} px wide.")
    if script:
        test = client.call("Runtime.evaluate", expression=script, awaitPromise=True, returnByValue=True)
        if test.get("exceptionDetails") or test.get("result", {}).get("value") is not True:
            details = test.get("exceptionDetails", {})
            raise RuntimeError(details.get("exception", {}).get("description") or "The project smoke script did not return true.")
    if client.errors:
        raise RuntimeError(client.errors[0][:500])


def connect(port_file, process):
    import websocket

    deadline = time.monotonic() + 25
    while not port_file.exists():
        if process.poll() is not None:
            raise RuntimeError("Chromium exited before opening DevTools. See the Chromium log.")
        if time.monotonic() > deadline:
            raise TimeoutError("Chromium startup timed out. See the Chromium log.")
        time.sleep(.05)
    port = int(port_file.read_text().splitlines()[0])
    with urlopen(f"http://127.0.0.1:{port}/json/list", timeout=3) as response:
        page = next(page for page in json.load(response) if page["type"] == "page")
    try:
        return websocket.create_connection(page["webSocketDebuggerUrl"], timeout=3, suppress_origin=True)
    except websocket.WebSocketException as error:
        raise RuntimeError(f"Could not connect to Chromium DevTools: {error}") from error


def use_angi_web():
    return not os.environ.get("AGX_SWARM_CHROMIUM") and web_smoke.available()


def run(page, expected, script, log):
    use_web = use_angi_web()
    executable = None if use_web else chromium()
    if not (use_web or executable):
        return {"status": "unavailable", "engine": "Browser", "detail": "ANGI Web and Chromium verification are unavailable."}
    # Serve only the built directory, to a loopback port, with an ephemeral browser profile.
    with ThreadingHTTPServer(("127.0.0.1", 0), partial(StaticBundle, directory=str(page.parent))) as server:
        Thread(target=server.serve_forever, daemon=True).start()
        entry = "" if page.name == "index.html" else quote(page.name)
        url = f"http://127.0.0.1:{server.server_port}/{entry}"
        try:
            if use_web:
                return web_smoke.run(url, VIEWPORTS, expected, script, log)
            return run_chromium(executable, url, expected, script, log)
        finally:
            server.shutdown()


def run_chromium(executable, url, expected, script, log):
    try:
        with tempfile.TemporaryDirectory(prefix="angi-browser-") as profile, log.open("w") as output:
            arguments = [executable, "--headless", "--ozone-platform=headless", "--disable-gpu",
                         "--disable-background-networking", "--no-first-run", "--remote-debugging-port=0",
                         f"--user-data-dir={profile}", "about:blank"]
            with subprocess.Popen(arguments, stdin=subprocess.DEVNULL,
                                  stdout=output, stderr=subprocess.STDOUT) as process:
                try:
                    socket = connect(Path(profile) / "DevToolsActivePort", process)
                    try:
                        client = DevTools(socket)
                        client.call("Page.enable")
                        client.call("Runtime.enable")
                        results = []
                        for viewport in VIEWPORTS:
                            detail = ""
                            try:
                                inspect(client, f"{url}?viewport={viewport[0]}", viewport, expected, script)
                            except (OSError, ValueError, RuntimeError, TimeoutError) as error:
                                detail = str(error)
                            results.append({"viewport": list(viewport[:2]), "passed": not detail, "detail": detail})
                    finally:
                        socket.close()
                finally:
                    if process.poll() is None:
                        process.terminate()
                        try:
                            process.wait(timeout=3)
                        except subprocess.TimeoutExpired:
                            process.kill()
            return {"status": "passed" if all(item["passed"] for item in results) else "failed", "viewports": results, "engine": "Chromium"}
    except (OSError, ImportError, ValueError, RuntimeError, TimeoutError, StopIteration) as error:
        return {"status": "unavailable", "engine": "Chromium", "detail": str(error)}
