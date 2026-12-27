"""The test scripts once more, with an ordinary Python and the `genga` package from python/:
    GENGA=target/debug/genga python3 crates/genga-py/tests/cpython.py [names]
Each one must make what the real Blender made (data/blender.json)."""
import json
import os
import re
import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "../../../python"), HERE]


def one(name):
    import compare
    import dump

    path = f"{HERE}/scripts/{name}.py"
    text = open(path).read()
    differs, needs = compare.expected(text)
    try:
        exec(compile(text, path, "exec"), {"__name__": "__main__", "__file__": path})
    except Exception as e:
        if needs:
            return print("needs", ", ".join(needs) + ":", str(e).splitlines()[0][:200])
        raise
    want = json.load(open(HERE + "/data/blender.json"))[name]
    bad = [d for d in compare.diff(want, dump.dump()) if not any(re.search(e, d) for e in differs)]
    print("DIFFERENT " + " | ".join(bad)[:600] if bad else "ok")


def run(name):
    r = subprocess.run([sys.executable, "-B", __file__, "--one", name], capture_output=True, text=True, timeout=300)
    return name, (r.stdout.strip().splitlines() or ["?"])[-1] if not r.returncode else "FAILED " + r.stderr.strip()[-600:]


if __name__ == "__main__":
    if sys.argv[1:2] == ["--one"]:
        import genga  # noqa: F401  makes bpy known

        one(sys.argv[2])
    else:
        names = sys.argv[1:] or sorted(f[:-3] for f in os.listdir(HERE + "/scripts") if f.endswith(".py"))
        with ThreadPoolExecutor(4) as pool:
            out = list(pool.map(run, names))
        bad = [x for x in out if not x[1].startswith(("ok", "needs"))]
        for n, x in out:
            print(n, x)
        print(len(out) - len(bad), "of", len(out), "as in Blender")
        sys.exit(bool(bad))
