"""Stands in for an AI service on your own machine: python3 service.py

It gives every question the same answer, and refuses the key `wrong`. The page and its examples use it too.
"""
import json
from http.server import BaseHTTPRequestHandler, HTTPServer

ANSWER = {
    "object": "chat.completion",
    "choices": [{
        "index": 0,
        "message": {
            "role": "assistant",
            "content": "Air scatters blue light more than red light.\nSo blue reaches you from the whole sky.",
        },
        "finish_reason": "stop",
    }],
}


class Service(BaseHTTPRequestHandler):
    def do_POST(self):
        self.rfile.read(int(self.headers["content-length"]))
        if self.headers["authorization"] == "Bearer wrong":
            self.reply(401, {"error": {"message": "wrong key"}})
        else:
            self.reply(200, ANSWER)

    def do_GET(self):
        self.reply(200, {"name": "Rob", "battery": 7, "colour": "green"})

    def reply(self, status, value):
        body = json.dumps(value).encode()
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


HTTPServer(("127.0.0.1", 8642), Service).serve_forever()
