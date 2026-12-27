FROM python:3.13-alpine
USER 65532:65532
EXPOSE 8080
CMD ["python3", "-B", "-c", "import socketserver\nclass Ready(socketserver.BaseRequestHandler):\n    def handle(self): self.request.sendall(b'ready')\nsocketserver.TCPServer(('0.0.0.0',8080),Ready).serve_forever()"]
