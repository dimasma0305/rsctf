"""Disposable workload. Only the two local fixture listeners receive TCP checks."""

import errno
import os
from pathlib import Path
import socket
import socketserver
import sys


def check_isolation(owner, peer):
    # UDP connect performs a route lookup without transmitting any payload.
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as probe:
        assert probe.connect_ex(("192.0.2.1", 9)) == errno.ENETUNREACH
    for endpoint in (owner, peer):
        host, port = endpoint.split(":")
        with socket.socket() as probe:
            probe.settimeout(1)
            result = probe.connect_ex((host, int(port)))
            assert result in (errno.EAGAIN, errno.ETIMEDOUT, errno.ENETUNREACH), result
    print("isolated")


class Ready(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.sendall(b"ready")


def serve():
    # A root bootstrap writes ephemeral state outside /tmp, then serves unprivileged.
    marker = Path("/home/fixture/ready")
    marker.parent.mkdir(exist_ok=True)
    marker.write_text("ready")
    marker.chmod(0o444)
    os.setgroups([])
    os.setgid(65532)
    os.setuid(65532)
    assert os.geteuid() == os.getegid() == 65532
    assert marker.read_text() == "ready"
    with socketserver.TCPServer(("0.0.0.0", 8080), Ready) as server:
        server.serve_forever()


if __name__ == "__main__":
    if sys.argv[1:2] == ["check"]:
        check_isolation(*sys.argv[2:])
    else:
        serve()
