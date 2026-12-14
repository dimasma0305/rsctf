# RSCTF worker protocol

This crate is the runtime-independent wire contract between the RSCTF network owner
and trusted workers. The shipped worker supports Linux Docker Engine and native
Windows Docker Engine in Windows-container mode. The crate intentionally contains no
Docker, Kubernetes, database, or HTTP implementation.

- TLS 1.3 with mutual authentication is required by the two endpoints using this
  crate. The crate exposes distinct control and data ALPN identifiers.
- Control and connection handshakes use big-endian length-prefixed JSON capped at
  256 KiB.
- Data streams use a small `RSD1` preamble and an 8 KiB typed JSON header, followed
  by one status byte and raw bytes.
- `ValidatedWorkloadSpec` enforces immutable images, bounded resources, named ports,
  and game-mode safety gates. Only stateless Jeopardy services may have replicas.
- Revision 3 requires a coordinated server and worker upgrade. Hosted A&D
  workloads are stateless. Workers verify images and existing mounts before
  replacing a generation. Unknown workload fields and old revisions are rejected.

The protocol revision is solely a wire-compatibility identifier. It does not version
or otherwise change scoring.
