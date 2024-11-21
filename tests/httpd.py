#!/usr/bin/env python3
#
# This is a very dummy web server that listens on 127.0.0.1:8080 for incoming
# HTTP requests, responding to them with the client address.

from http.server import HTTPServer, BaseHTTPRequestHandler
import sys

host = "127.0.0.1"
port = 8080

class Server(BaseHTTPRequestHandler):
    def do_GET(self):
        (client_addr, _) = self.client_address

        self.send_response(200)
        self.send_header("Content-Type", "text/plain")
        self.end_headers()
        self.wfile.write(bytes(client_addr, "utf-8"))

server = HTTPServer((host, port), Server)
server.serve_forever()
