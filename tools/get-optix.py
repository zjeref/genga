#!/usr/bin/env python3
"""Fetch NVIDIA's OptiX libraries for Genga under WSL.

Genga renders fastest with OptiX: it uses the ray-tracing cores of RTX cards and NVIDIA's AI denoiser.
On Windows and on plain Linux OptiX comes with the graphics driver, and you do not need this program.
Under WSL 2 the driver only brings CUDA; its libnvoptix.so.1 is a stub. The usual way around this,
found by the community and used with other renderers too, is to take the missing libraries out of
NVIDIA's official Linux driver of the same generation. NVIDIA does not support this, but nothing is
installed or replaced: the files go to a folder of their own and only Genga looks there. To undo it,
delete the folder.

The program finds your driver version, downloads the closest Linux driver package from nvidia.com
(about 400 MB), checks it, and keeps these files (about 330 MB):
  libnvoptix, libnvidia-rtcore, libnvidia-gpucomp, libnvidia-ptxjitcompiler, nvoptix.bin (denoiser)
The rest of the package is thrown away; no program in it is started and no root rights are needed.
The files belong to NVIDIA and come with NVIDIA's licence, which is kept next to them.

After an update of the Windows driver run it again if Genga says that OptiX is gone.
"""
import argparse, hashlib, os, re, shutil, subprocess, sys, tarfile, tempfile, urllib.error, urllib.request
from pathlib import Path

LISTING = "https://download.nvidia.com/XFree86/Linux-x86_64/"
FILES = "https://us.download.nvidia.com/XFree86/Linux-x86_64/"
NEEDED = ("libnvoptix.so", "libnvidia-rtcore.so", "libnvidia-gpucomp.so", "libnvidia-ptxjitcompiler.so", "nvoptix.bin")


def key(version):
    return [int(n) for n in version.split(".")]


def fetch(url, timeout=30):
    request = urllib.request.Request(url, headers={"User-Agent": "Mozilla/5.0 (X11; Linux x86_64)"})
    return urllib.request.urlopen(request, timeout=timeout)


def driver_version():
    """Version of the CUDA library, not of the Windows driver, which counts differently."""
    for tool in ("nvidia-smi", "/usr/lib/wsl/lib/nvidia-smi"):
        try:
            text = subprocess.run([tool], capture_output=True, text=True, timeout=60).stdout
        except (OSError, subprocess.TimeoutExpired):
            continue
        found = re.search(r"NVIDIA-SMI\s+(\d+(?:\.\d+)+)", text)
        if found:
            return found[1]
    sys.exit("No NVIDIA driver was found (nvidia-smi does not run). Install the NVIDIA driver for Windows first, or name a version with --version.")


def closest(have, versions):
    """The same generation if there is one (the newest that is not newer, else the oldest), else the nearest older one."""
    versions = sorted(set(versions), key=key)
    same = [v for v in versions if key(v)[0] == key(have)[0]]
    older = [v for v in same if key(v) <= key(have)]
    if older or same:
        return older[-1] if older else same[0]
    older = [v for v in versions if key(v) < key(have)]
    return older[-1] if older else None


def available():
    with fetch(LISTING) as r:
        return re.findall(r"href=['\"](\d+(?:\.\d+)+)/['\"]", r.read().decode("utf-8", "replace"))


def download(version, target):
    name = f"NVIDIA-Linux-x86_64-{version}.run"
    url = f"{FILES}{version}/{name}"
    expected = None
    try:
        with fetch(url + ".sha256sum") as r:
            expected = r.read().decode().split()[0]
    except (urllib.error.URLError, IndexError):
        print("NVIDIA lists no checksum for this version; it cannot be checked.")
    print(f"Downloading {url}")
    digest = hashlib.sha256()
    with fetch(url, 60) as r, open(target, "wb") as out:
        total, done = int(r.headers.get("Content-Length") or 0), 0
        while block := r.read(1 << 20):
            out.write(block)
            digest.update(block)
            done += len(block)
            print(f"\r  {done >> 20} of {total >> 20} MB", end="", flush=True)
    print()
    if total and done != total:
        sys.exit("The download was cut off. Run the program again.")
    if expected and digest.hexdigest() != expected:
        sys.exit("The download does not match NVIDIA's checksum. Run the program again.")


class Unpacked:
    """Reads the packed part of the driver: a shell script, then a compressed tar archive."""

    def __init__(self, path):
        self.process = None
        f = open(path, "rb")
        head = f.read(1 << 16)
        skip = re.search(rb"^skip=(\d+)", head, re.M)
        if not head.startswith(b"#!") or not skip:
            sys.exit(f"{path} is not one of NVIDIA's .run packages.")
        f.seek(0)
        for _ in range(int(skip[1]) - 1):
            f.readline()
        start = f.tell()
        magic = f.read(6)
        f.seek(start)
        if magic.startswith(b"\x28\xb5\x2f\xfd"):
            try:
                from compression import zstd  # Python 3.14
                self.stream = zstd.ZstdFile(f)
            except ImportError:
                if not shutil.which("zstd"):
                    sys.exit("This package is packed with zstd. Install it (sudo apt install zstd), or use Python 3.14 or newer, and run this again.")
                os.lseek(f.fileno(), start, os.SEEK_SET)
                self.process = subprocess.Popen(["zstd", "-dc", "--long=31"], stdin=f, stdout=subprocess.PIPE)
                self.stream = self.process.stdout
        elif magic.startswith(b"\xfd7zXZ"):
            import lzma
            self.stream = lzma.LZMAFile(f)
        elif magic.startswith(b"\x1f\x8b"):
            import gzip
            self.stream = gzip.GzipFile(fileobj=f)
        else:
            sys.exit(f"{path} is packed in an unknown way; please report this version.")

    def read(self, n):
        return self.stream.read(n)


def unpack(package, folder):
    """Copy the needed files out of the package. Returns their names."""
    found = []
    with tarfile.open(fileobj=Unpacked(package), mode="r|") as tar:
        for member in tar:
            parts = [p for p in member.name.split("/") if p not in ("", ".")]
            if not member.isfile() or "32" in parts[:-1] or not parts:
                continue
            name = parts[-1]
            # the licence of the driver lies at the top; other folders have some for their own files
            depth = len(parts) - (1 if parts[0].startswith("NVIDIA-Linux") else 0)
            if name.startswith(NEEDED) or (name == "LICENSE" and depth == 1):
                with tar.extractfile(member) as source, open(folder / name, "wb") as out:
                    shutil.copyfileobj(source, out, 1 << 20)
                found.append(name)
                print(f"  {name}  {member.size / 1e6:.0f} MB")
    missing = [n for n in NEEDED if not any(f.startswith(n) for f in found)]
    if missing:
        sys.exit(f"The package holds no {', '.join(missing)}. It may be too old or too new; try another --version.")
    return found


def main():
    data = Path(os.environ.get("XDG_DATA_HOME") or Path.home() / ".local/share") / "genga/optix"
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--version", help="driver package to use, e.g. 615.78.08 (default: the closest to your driver)")
    p.add_argument("--file", type=Path, help="a NVIDIA-Linux-x86_64-*.run that you already have; nothing is downloaded")
    p.add_argument("--to", type=Path, default=data, help=f"folder that gets a sub-folder per version (default: {data})")
    p.add_argument("--list", action="store_true", help="only show your driver, the packages of its generation and the choice")
    p.add_argument("--force", action="store_true", help="fetch again even if the files are there")
    a = p.parse_args()
    if sys.platform != "linux":
        sys.exit("This is only needed inside WSL. On Windows OptiX is part of the NVIDIA driver.")

    version = a.version
    if a.file and not version:
        found = re.search(r"(\d+(?:\.\d+)+)", a.file.name)
        version = found[1] if found else sys.exit("Cannot tell the version from the file name; add --version.")
    if not version or a.list:
        have = driver_version()
        try:
            versions = available()
        except urllib.error.URLError as e:
            sys.exit(f"Cannot read {LISTING}: {e}. Check the connection, or pass --version or --file.")
        choice = version or closest(have, versions) or sys.exit(f"There is no package near version {have}; choose one from {LISTING} with --version.")
        print(f"Your driver: {have}. Package: {choice}.")
        if a.list:
            print("Same generation:", ", ".join(sorted({v for v in versions if key(v)[0] == key(have)[0]}, key=key)) or "none")
            return
        version = choice
    if not re.fullmatch(r"\d+(\.\d+)+", version):
        sys.exit(f"{version} is not a version such as 615.78.08.")

    folder = a.to / version
    if folder.exists() and not a.force:
        print(f"{folder} is there already. Use --force to fetch it again.")
        return
    a.to.mkdir(parents=True, exist_ok=True)
    # a finished folder appears at once, never half of one
    with tempfile.TemporaryDirectory(prefix=".new-", dir=a.to) as work:
        work = Path(work)
        package = a.file or work / "driver.run"
        if not a.file:
            download(version, package)
        print("Unpacking")
        new = work / version
        new.mkdir()
        unpack(package, new)
        if folder.exists():
            shutil.rmtree(folder)
        new.rename(folder)
    print(f"Done: {folder}\nGenga finds it by itself; check with: genga call new render.devices")


if __name__ == "__main__":
    main()
