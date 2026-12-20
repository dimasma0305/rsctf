FROM ubuntu:24.04
RUN apt-get update && apt-get install -y --no-install-recommends \
    libpcap0.8t64 libssl3t64 iproute2 iptables && rm -rf /var/lib/apt/lists/*
