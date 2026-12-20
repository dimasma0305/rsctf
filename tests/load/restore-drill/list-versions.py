"""Decode bounded, ordered loopback S3 listings without losing delete markers."""

import json
import sys
from pathlib import Path
from xml.etree import ElementTree


def decode(payload):
    if len(payload) > 2 * 1024 * 1024 or b"<!" in payload:
        raise ValueError("Unsupported S3 response")
    root = ElementTree.fromstring(payload.decode("utf-8"))
    for node in root.iter():
        node.tag = node.tag.split("}")[-1]
    if root.tag == "VersioningConfiguration":
        return root.findtext("Status", "Disabled")
    if root.tag != "ListVersionsResult" or root.findtext("IsTruncated") != "false":
        raise ValueError("Incomplete version inventory")
    rows = []
    for item in root:
        if item.tag in ("DeleteMarker", "Version"):
            rows.append({
                "key": item.findtext("Key"),
                "version": item.findtext("VersionId"),
                "deleted": item.tag == "DeleteMarker",
                "latest": item.findtext("IsLatest"),
                "modified": item.findtext("LastModified"),
            })
    return rows


if __name__ == "__main__":
    print(json.dumps(decode(Path(sys.argv[1]).read_bytes())))
