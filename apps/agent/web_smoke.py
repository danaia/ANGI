"""Run a sandboxed ANGI Web viewport and optional JavaScript interaction."""
import json
import os
from pathlib import Path
import subprocess

ENGINE = "ANGI Web (WebKit)"
HOST = Path("/usr/libexec/agx-web-smoke")


def available():
    return os.access(HOST, os.X_OK)


def inspect(url, viewport, expected, script, log):
    width, height, _ = viewport
    assertions = f"""
        const expected = {json.dumps(expected)};
        let missing = expected;
        let content = false;
        for (let step = 0; step < 35; ++step) {{
            if (window.__angiSmokeError) return window.__angiSmokeError;
            const text = document.body?.innerText.trim() ?? '';
            content = Boolean(text || document.querySelector('canvas'));
            missing = expected.filter(item => !text.includes(item));
            if (content && !missing.length) break;
            await new Promise(resolve => setTimeout(resolve, 100));
        }}
        if (missing.length) return 'Expected visible text missing: ' + missing.join(', ');
        if (!content) return 'The preview did not render any content.';
        if (window.innerWidth !== {width})
            return 'Expected viewport width {width} px, measured ' + window.innerWidth + ' px.';
        if (document.documentElement.scrollWidth > {width})
            return 'Horizontal overflow: content is ' + document.documentElement.scrollWidth + ' px wide.';
    """
    if script:
        assertions += f"""
        if (await ({script.strip().removesuffix(';')}\n) !== true)
            return 'The project smoke script did not return true.';
        """
    assertions += "\nreturn window.__angiSmokeError || true;"
    result = subprocess.run([HOST, url, str(width), str(height)], text=True, input=assertions,
                            capture_output=True, timeout=25)
    if result.stdout:
        log.write(result.stdout)
    if result.stderr:
        log.write(result.stderr)
    detail = next((line.removeprefix("ANGI_WEB_SMOKE: ") for line in result.stdout.splitlines()
                   if line.startswith("ANGI_WEB_SMOKE: ")), "")
    if result.returncode == 0:
        return "passed", ""
    if result.returncode == 1:
        return "failed", detail[:700] or "The ANGI Web smoke check failed."
    return "unavailable", detail[:700] or "Could not start the ANGI Web verifier. See the browser log."


def run(url, viewports, expected, script, log):
    try:
        results = []
        with log.open("w") as output:
            for viewport in viewports:
                status, detail = inspect(url, viewport, expected, script, output)
                if status == "unavailable":
                    return {"status": status, "engine": ENGINE, "detail": detail}
                results.append({"viewport": list(viewport[:2]), "passed": status == "passed", "detail": detail})
        return {"status": "passed" if all(item["passed"] for item in results) else "failed",
                "engine": ENGINE, "viewports": results}
    except (OSError, subprocess.TimeoutExpired) as error:
        return {"status": "unavailable", "engine": ENGINE, "detail": str(error)}
