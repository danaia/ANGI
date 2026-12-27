"""Small web search and text reader for Pi Dev."""
import html
from html.parser import HTMLParser
import json
import re
import sys
import urllib.parse
import urllib.request
import xml.etree.ElementTree as ET

MAX_BYTES = 1_500_000


def fetch(url):
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (compatible; ANGI/1.0)"})
    with urllib.request.urlopen(request, timeout=15) as response:
        if response.geturl().split(":", 1)[0] not in ("http", "https"):
            raise ValueError("Unsupported address.")
        content = response.read(MAX_BYTES + 1)
        if len(content) > MAX_BYTES:
            content = content[:MAX_BYTES]
        return content, response.geturl(), response.headers.get_content_charset() or "utf-8"


class Page(HTMLParser):
    def __init__(self):
        super().__init__(convert_charrefs=True)
        self.hidden = 0
        self.parts = []

    def handle_starttag(self, tag, attrs):
        if tag in ("script", "style", "noscript", "svg", "nav", "footer", "header"):
            self.hidden += 1
        elif tag in ("p", "div", "br", "li", "h1", "h2", "h3", "article"):
            self.parts.append("\n")

    def handle_endtag(self, tag):
        if tag in ("script", "style", "noscript", "svg", "nav", "footer", "header") and self.hidden:
            self.hidden -= 1
        elif tag in ("p", "div", "li", "h1", "h2", "h3", "article"):
            self.parts.append("\n")

    def handle_data(self, data):
        if not self.hidden:
            self.parts.append(data)


def search(query):
    if not query.strip() or len(query) > 500:
        raise ValueError("Enter a search of at most 500 characters.")
    url = "https://www.bing.com/search?" + urllib.parse.urlencode({"q": query, "format": "rss"})
    data, _, _ = fetch(url)
    root = ET.fromstring(data)
    results = []
    for item in root.findall("./channel/item")[:6]:
        results.append({name: html.unescape(item.findtext(name, default="")) for name in ("title", "link", "description", "pubDate")})
    return {"query": query, "results": results}


def read(url):
    parsed = urllib.parse.urlsplit(url)
    if parsed.scheme not in ("https", "http") or not parsed.hostname:
        raise ValueError("Enter an HTTP or HTTPS address.")
    data, final_url, charset = fetch(url)
    parser = Page()
    parser.feed(data.decode(charset, errors="replace"))
    text = re.sub(r"\n\s*\n+", "\n", "".join(parser.parts))
    return {"url": final_url, "text": text.strip()[:16000]}


def main():
    try:
        operation, value = sys.argv[1:]
        result = search(value) if operation == "search" else read(value) if operation == "read" else None
        if result is None:
            raise ValueError("Unknown web operation.")
        print(json.dumps(result, ensure_ascii=False))
    except Exception as error:
        print(json.dumps({"error": f"Web lookup failed: {error}"}))
        sys.exit(1)


if __name__ == "__main__":
    main()
