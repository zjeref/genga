#!/usr/bin/env python3
"""Stands in for the `claude` program in tests: answers in the same stream of JSON lines, and really
uses the tools of the window. What it does depends on a word in the request."""
import json, os, re, socket, subprocess, sys, time

args = sys.argv[1:]


def option(name):
    return args[args.index(name) + 1] if name in args else None


def out(v):
    v.setdefault("session_id", SESSION)
    print(json.dumps(v), flush=True)


SESSION = option("--resume") or "3f0c5b1e-6d0e-4a53-9a0f-5a4f1c2d7e11"
need = {"-p", "--input-format", "--output-format", "--verbose", "--include-partial-messages", "--strict-mcp-config", "--allowedTools", "--mcp-config"}
if missing := need - set(args):
    sys.exit(f"error: missing {missing}")
said = json.loads(sys.stdin.readline())["message"]["content"]
text = said[0]["text"]
log = os.environ.get("FAKE_CLAUDE_LOG")
if log:
    open(log, "a").write(json.dumps({"args": args, "text": text, "picture": len(said) > 1 and len(said[1]["source"]["data"]) or 0}) + "\n")

if "login" in text:
    out({"type": "system", "subtype": "init", "mcp_servers": [], "tools": []})
    out({"type": "assistant", "message": {"id": "m0", "role": "assistant", "content": [{"type": "text", "text": "Not logged in · Please run /login"}], "usage": {"input_tokens": 0, "output_tokens": 0}}, "parent_tool_use_id": None})
    out({"type": "result", "subtype": "success", "is_error": True, "result": "Not logged in · Please run /login", "total_cost_usd": 0})
    sys.exit(1)
if "old program" in text:
    sys.exit("error: unknown option '--strict-mcp-config'")

server = json.load(open(option("--mcp-config")))["mcpServers"]["genga"]


class Window:
    """The tools, through `genga mcp` when that is what the settings name, else straight at the window's door."""

    def __init__(self):
        self.n = 0
        if os.path.basename(server["command"]) == "genga":
            self.p = subprocess.Popen([server["command"], *server["args"]], env={**os.environ, **server["env"]}, stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
            self.rpc("initialize", {"protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": {"name": "claude-code", "version": "2"}})
            return
        self.p = None
        data = os.environ.get("XDG_DATA_HOME") or os.path.expanduser("~/.local/share")
        door = json.load(open(f"{data}/genga/live-{server['env']['GENGA_WINDOW']}.json"))
        s = socket.create_connection(("127.0.0.1", door["port"]))
        self.w = s.makefile("rw")
        self.send({"genga": 1, "secret": door["secret"], "client": server["env"]["GENGA_CLIENT"]})
        self.w.readline()

    def send(self, v):
        self.w.write(json.dumps(v) + "\n")
        self.w.flush()

    def rpc(self, method, params):
        self.n += 1
        self.p.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.n, "method": method, "params": params}) + "\n")
        self.p.stdin.flush()
        while True:
            v = json.loads(self.p.stdout.readline())
            if v.get("id") == self.n:
                return v

    def call(self, tool, params):
        if self.p:
            r = self.rpc("tools/call", {"name": tool, "arguments": params})["result"]
            c = [{"type": "text", "text": x["text"]} if x["type"] == "text" else {"type": "image", "source": {"type": "base64", "media_type": x["mimeType"], "data": x["data"]}} for x in r["content"]]
            return c, r.get("isError", False)
        self.n += 1
        self.send({"id": self.n, "tool": tool, "params": params})
        while True:
            v = json.loads(self.w.readline())
            if v.get("id") == self.n and ("text" in v or "error" in v):
                break
        if "error" in v:
            return [{"type": "text", "text": v["error"]}], True
        kind = lambda d: "image/png" if d.startswith("iVBOR") else "image/jpeg"
        return [{"type": "text", "text": v["text"]}] + [{"type": "image", "source": {"type": "base64", "media_type": kind(d), "data": d}} for d in v["images"]], False


messages = 0


def message(blocks, tokens):
    """One answer of the model, piece by piece as the real one sends it, then once more as a whole."""
    global messages
    messages += 1
    mid = f"msg_{messages:02}"
    ev = lambda e: out({"type": "stream_event", "event": e, "parent_tool_use_id": None})
    ev({"type": "message_start", "message": {"id": mid, "role": "assistant", "content": [], "usage": {"input_tokens": 12, "cache_read_input_tokens": tokens, "output_tokens": 1}}})
    for i, b in enumerate(blocks):
        if b["type"] == "text":
            ev({"type": "content_block_start", "index": i, "content_block": {"type": "text", "text": ""}})
            for w in re.findall(r"\S+\s*", b["text"]):
                ev({"type": "content_block_delta", "index": i, "delta": {"type": "text_delta", "text": w}})
        else:
            ev({"type": "content_block_start", "index": i, "content_block": {"type": "tool_use", "id": b["id"], "name": b["name"], "input": {}}})
            j = json.dumps(b["input"])
            for k in range(0, len(j), 40):
                ev({"type": "content_block_delta", "index": i, "delta": {"type": "input_json_delta", "partial_json": j[k:k + 40]}})
        out({"type": "assistant", "message": {"id": mid, "role": "assistant", "content": [b], "usage": {"input_tokens": 12, "cache_read_input_tokens": tokens, "output_tokens": 8}}, "parent_tool_use_id": None})
        ev({"type": "content_block_stop", "index": i})
    ev({"type": "message_delta", "delta": {"stop_reason": "end_turn"}, "usage": {"output_tokens": 60 + 40 * len(blocks)}})
    ev({"type": "message_stop"})


uses = 0


def use(tool, params, before="", tokens=9000):
    global uses
    uses += 1
    b = {"type": "tool_use", "id": f"toolu_{uses:03}", "name": f"mcp__genga__{tool}", "input": params}
    message(([{"type": "text", "text": before}] if before else []) + [b], tokens)
    content, bad = window.call(tool, params)
    out({"type": "user", "message": {"role": "user", "content": [{"type": "tool_result", "tool_use_id": b["id"], "is_error": bad, "content": content}]}, "parent_tool_use_id": None})


out({"type": "system", "subtype": "init", "cwd": os.getcwd(), "model": option("--model") or "claude", "tools": ["mcp__genga__genga_run"], "mcp_servers": [{"name": "genga", "status": "connected"}], "permissionMode": "default"})
if "talk" in text:
    message([{"type": "text", "text": "The mug is **0.09 m** wide. Things to try:\n- a thicker handle\n- a `glaze` material"}], 4000)
else:
    window = Window()
    if "slow" in text:
        use("genga_run", {"ops": [{"op": "object.add", "type": "cube", "name": "First", "location": [3, 0, 1]}]}, "Starting.")
        time.sleep(60)
    use("genga_run", {"ops": [
        {"op": "object.delete", "objects": "Cube"},
        {"op": "recipe.run", "name": "Table", "as": "Desk", "width": 1.4, "depth": 0.65},
        {"op": "recipe.run", "name": "Mug", "location": [0.35, -0.1, 0.75]},
        {"op": "recipe.run", "name": "Floor Lamp", "as": "Lamp", "inputs": {"height": 0.5}, "location": [-0.45, 0.1, 0.75]},
    ]}, "I'll set a desk with a lamp and a mug.")
    use("genga_run", {"ops": [{"op": "light.rig", "preset": "studio"}, {"op": "object.colour", "name": "x"}]}, tokens=11000)
    use("genga_run", {"ops": [{"op": "light.rig", "preset": "studio"}, {"op": "camera.frame", "direction": [-0.6, -1, 0.5]}]}, "That operator does not exist; I'll leave it out.", 12000)
    use("genga_look", {"size": 480}, tokens=12500)
    message([{"type": "text", "text": "The desk is ready: **a lamp** at the left, a mug at the right. Tell me if the lamp should be on."}], 13000)
out({"type": "result", "subtype": "success", "is_error": False, "num_turns": messages, "duration_ms": 5000, "result": "done", "total_cost_usd": 0.0425 if messages > 1 else 0.004, "usage": {"input_tokens": 12, "output_tokens": 300}})
