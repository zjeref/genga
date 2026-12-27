"""The open window: `genga.window.run(code)`."""

import json
import os
import socket


def run(code, args=()):
    """Run a script in the window, as one undo step there. Gives what it printed; raises RuntimeError
    with its traceback when it failed (then nothing was changed)."""
    base = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
    try:
        with open(os.path.join(base, "genga", "live.json")) as f:
            live = json.load(f)
        s = socket.create_connection(("127.0.0.1", live["port"]), 5)
    except (OSError, ValueError, KeyError):
        raise RuntimeError("no Genga window is open; start `genga`, or work without it: genga.open(path), bpy..., genga.save(path)") from None
    with s, s.makefile("rw", encoding="utf-8", newline="\n") as f:
        def send(v):
            f.write(json.dumps(v) + "\n")
            f.flush()

        def receive():
            line = f.readline()
            if not line:
                raise RuntimeError("the Genga window closed the connection")
            return json.loads(line)

        send({"genga": 1, "secret": live["secret"], "client": "Python"})
        receive()
        s.settimeout(None)
        send({"id": 1, "tool": "genga_python", "params": {"code": code, "args": list(args)}})
        while True:
            a = receive()
            if "error" in a:
                raise RuntimeError(a["error"])
            if "text" in a:
                return a["text"]
