#!/usr/bin/env python3
"""Static PWA server for Anyset (`target/web`) with Brotli/gzip sibling negotiation
and proper MIME/Cache-Control headers for WebAssembly + Service Workers."""

import argparse
import functools
import http.server
import mimetypes
import os
import pathlib
import socketserver


NO_CACHE_FILES = {"", "index.html", "sw.js", "manifest.webmanifest", "assets.json"}


class PwaRequestHandler(http.server.SimpleHTTPRequestHandler):
    extensions_map = {
        **http.server.SimpleHTTPRequestHandler.extensions_map,
        ".wasm": "application/wasm",
        ".js": "text/javascript; charset=utf-8",
        ".mjs": "text/javascript; charset=utf-8",
        ".json": "application/json; charset=utf-8",
        ".webmanifest": "application/manifest+json; charset=utf-8",
        ".svg": "image/svg+xml",
        ".png": "image/png",
        ".webp": "image/webp",
        ".ttf": "font/ttf",
    }

    def __init__(self, *args, directory=None, **kwargs):
        self._encoding_to_send = None
        self._logical_rel = ""
        super().__init__(*args, directory=directory, **kwargs)

    def send_head(self):
        self._encoding_to_send = None
        path = self.translate_path(self.path)
        if os.path.isdir(path):
            index = os.path.join(path, "index.html")
            if os.path.isfile(index):
                path = index

        rel = os.path.relpath(path, self.directory).replace(os.sep, "/")
        if rel == ".":
            rel = ""
        self._logical_rel = rel

        ctype = self.guess_type(path)
        chosen_path = path

        accept = self.headers.get("Accept-Encoding", "")
        if os.path.isfile(path):
            for enc, ext in (("br", ".br"), ("gzip", ".gz")):
                if enc in accept and os.path.isfile(path + ext):
                    chosen_path = path + ext
                    self._encoding_to_send = enc
                    break

        try:
            f = open(chosen_path, "rb")
        except OSError:
            self.send_error(404, "File not found")
            return None

        try:
            fs = os.fstat(f.fileno())
            self.send_response(200)
            self.send_header("Content-Type", ctype)
            self.send_header("Content-Length", str(fs.st_size))
            self.send_header("Last-Modified", self.date_time_string(fs.st_mtime))
            if self._encoding_to_send:
                self.send_header("Content-Encoding", self._encoding_to_send)
                self.send_header("Vary", "Accept-Encoding")
            if self._logical_rel in NO_CACHE_FILES:
                self.send_header("Cache-Control", "no-cache")
            else:
                self.send_header("Cache-Control", "public, max-age=3600")
            self.end_headers()
            return f
        except Exception:
            f.close()
            raise


class ThreadingHTTPServer(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True
    allow_reuse_address = True


def main():
    parser = argparse.ArgumentParser(description="Serve Anyset PWA bundle with .br/.gz negotiation")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8765)
    parser.add_argument(
        "--dir",
        default=str(pathlib.Path(__file__).resolve().parent.parent / "target" / "web"),
    )
    args = parser.parse_args()

    mimetypes.add_type("application/wasm", ".wasm")
    mimetypes.add_type("application/manifest+json", ".webmanifest")
    mimetypes.add_type("image/webp", ".webp")

    handler = functools.partial(PwaRequestHandler, directory=args.dir)
    with ThreadingHTTPServer((args.host, args.port), handler) as httpd:
        print(f"Serving Anyset PWA from {args.dir} at http://{args.host}:{args.port}/", flush=True)
        httpd.serve_forever()


if __name__ == "__main__":
    main()
