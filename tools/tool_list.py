"""Writes crates/djc-jobs/tools.json and tools-linux.json: every file the game downloads for stems and beats, with its
checksum.

    python tools/tool_list.py

Change a version below or in tools/python-packages.txt, run this, then test both sets (docs/external-tools.md).
Needs only Python. Most checksums come from the publishers. A few files without one are downloaded.
"""

import hashlib
import json
import re
import urllib.request
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
UVR = "6.0.3"
PYTHON = ("20261009", "3.10.22")
TORCH = "2.10.0"
MAPPERATORINATOR = "da400e6aa72328a3180d8c638f104b6a86088e2a"
SLIDER = "ea28c484a0a542d6e094e25aa02e1529ff2c8313"
MODEL = "74f22583400d259bf424819e11027c17933efe54"

# Mapperatorinator reads the settings of these models, but does not use the models themselves.
WHISPER = {"base": "e37978b90ca9030d5170a5c07aadb050351a65bb", "small": "973afd24965f72e36ca33b3055d56a652f456b4d"}
# The first letters of the checksum are part of this name.
DEMUCS = "955717e8-8726e21a.th"

# Not a requirement that PyTorch lists itself, but one of `cuda-bindings`.
PATHFINDER = "cuda_pathfinder==1.3.3"
MB = 1_000_000


class Windows:
    out = "tools.json"
    site = "mapper-env/Lib/site-packages"
    python = "x86_64-pc-windows-msvc"
    wheel = "win_amd64"
    torch = "win_amd64"


class Linux:
    out = "tools-linux.json"
    site = "mapper-env/lib/python3.10/site-packages"
    python = "x86_64-unknown-linux-gnu"
    # Not musllinux, which is for Alpine.
    wheel = r"[\w.]*manylinux[\w.]*_x86_64[\w.]*"
    torch = "manylinux_2_28_x86_64"


def get(url):
    request = urllib.request.Request(url, headers={"User-Agent": "tool-list"})
    return urllib.request.urlopen(request, timeout=60)


def read_json(url):
    with get(url) as reply:
        return json.load(reply)


def entry(name, url, size, sha256, **how):
    return {"name": name, "url": url, "size": size, "sha256": sha256.lower(), **how}


def fetched(name, url, **how):
    """For files whose publisher gives no checksum."""
    with get(url) as reply:
        data = reply.read()
    return entry(name, url, len(data), hashlib.sha256(data).hexdigest(), **how)


def github(repo, tag):
    assets = read_json(f"https://api.github.com/repos/{repo}/releases/tags/{tag}")["assets"]
    return {a["name"]: (a["browser_download_url"], a["size"], a["digest"].removeprefix("sha256:")) for a in assets}


def package(line, system):
    name, version = line.split("==")
    files = read_json(f"https://pypi.org/pypi/{name}/{version}/json")["urls"]
    # Best match first: built for this Python, for any later one, for every system.
    wheel = system.wheel
    for kind in (rf"-cp310-cp310-{wheel}\.whl$", rf"-cp3\d+-abi3-{wheel}\.whl$", rf"-(py2\.)?py3\d*-none-{wheel}\.whl$",
                 r"-py310-none-any\.whl$", r"-(py2\.)?py3-none-any\.whl$", r"\.tar\.gz$"):
        # The one for the oldest Linux.
        for f in sorted(files, key=lambda f: int((re.findall(r"manylinux_2_(\d+)_", f["filename"]) or [0])[0])):
            if re.search(kind, f["filename"]):
                how = {"to": system.site}
                if f["filename"].endswith(".tar.gz"):
                    # Plain Python without a build step: only its packages in src/ are needed.
                    top = f["filename"].removesuffix(".tar.gz")
                    how |= {"strip": 2, "inner": f"{top}/src"}
                return entry(f["filename"], f["url"], f["size"], f["digests"]["sha256"], **how)
    raise SystemExit(f"{line} has no file for {system.__name__}")


def torch(kind, system):
    files = []
    for name in ("torch", "torchaudio"):
        page = get(f"https://download.pytorch.org/whl/{kind}/{name}/").read().decode()
        wheel = f"{name}-{TORCH}+{kind}-cp310-cp310-{system.torch}.whl"
        link = re.search(r'href="([^"]*' + re.escape(wheel.replace("+", "%2B")) + r')#sha256=(\w+)"', page)
        url = link[1] if link[1].startswith("http") else "https://download.pytorch.org" + link[1]
        head = urllib.request.Request(url, method="HEAD", headers={"User-Agent": "tool-list"})
        size = int(urllib.request.urlopen(head, timeout=60).headers["Content-Length"])
        files.append(entry(wheel, url, size, link[2], to=system.site))
        if system is Linux and name == "torch" and kind != "cpu":
            # The files for Windows include CUDA. Here they are packages of their own. triton is only for `torch.compile`.
            needs = re.findall(r"^Requires-Dist: ((?:nvidia|cuda)[\w-]*==[\w.]+)", get(url + ".metadata").read().decode(), re.M)
            files += [package(n, system) for n in [*needs, PATHFINDER]]
    return files


def model():
    base = f"https://huggingface.co/OliBomby/Mapperatorinator-v32/resolve/{MODEL}/"
    to = "models/mapperatorinator-v32"
    files = [fetched(n, base + n, to=to) for n in ("config.json", "generation_config.json", "tokenizer.json")]
    info = read_json(f"https://huggingface.co/api/models/OliBomby/Mapperatorinator-v32/revision/{MODEL}?blobs=true")
    big = next(s for s in info["siblings"] if s["rfilename"] == "model.safetensors")
    return files + [entry("model.safetensors", base + "model.safetensors", big["size"], big["lfs"]["sha256"], to=to)]


def demucs():
    """The model that splits songs. The UVR installer does not include it."""
    to = "models/uvr/Demucs_Models/v3_v4_repo"
    models = "https://github.com/TRvlvr/model_repo/releases/download/all_public_uvr_models"
    return [
        fetched("htdemucs.yaml", f"{models}/htdemucs.yaml", to=to),
        fetched(DEMUCS, f"https://dl.fbaipublicfiles.com/demucs/hybrid_transformer/{DEMUCS}", to=to),
    ]


def whisper(name, revision):
    # The layout of Hugging Face's cache. The game adds `refs/main`.
    to = f"cache/huggingface/hub/models--openai--whisper-{name}/snapshots/{revision}"
    url = f"https://huggingface.co/openai/whisper-{name}/resolve/{revision}/config.json"
    return fetched(f"whisper-{name}.json", url, to=to, rename="config.json")


def write(system, uvr):
    def stems(build, unpacked=None):
        start = f"UVR_v{UVR}{build}_setup" if system is Windows else f"UVR6_Linux{build}.tar.xz.part"
        names = sorted((n for n in uvr if n.startswith(start)), key=lambda n: (not n.endswith(".exe"), n))
        files = [entry(n, *uvr[n]) for n in names]
        return {"unpacked": unpacked or 3 * sum(f["size"] for f in files), "files": files}

    release, version = PYTHON
    python = f"cpython-{version}+{release}-{system.python}-install_only_stripped.tar.gz"
    lines = (ROOT / "tools/python-packages.txt").read_text().split()
    with ThreadPoolExecutor(12) as pool:
        packages = list(pool.map(lambda line: package(line, system), lines))
    source = "https://codeload.github.com/OliBomby"
    beats = [
        entry(python, *github("astral-sh/python-build-standalone", release)[python], to="mapper-env", strip=1),
        *packages,
        fetched("slider.zip", f"{source}/slider/zip/{SLIDER}", to=system.site, strip=1, inner=f"slider-{SLIDER}/slider"),
        fetched("mapperatorinator.zip", f"{source}/Mapperatorinator/zip/{MAPPERATORINATOR}", to="mapperatorinator", strip=1),
        *model(),
        *(whisper(*w) for w in WHISPER.items()),
    ]
    parts = {
        "demucs": {"unpacked": 90 * MB, "files": demucs()},
        "stems-rtx50": stems("_RTX50", (5724 if system is Windows else 7331) * MB),
        "stems-nvidia": stems(""),
        "stems-radeon": stems("_AMD"),
        **({"stems-directml": stems("_DirectML")} if system is Windows else {}),
        "beats": {"unpacked": (1600 if system is Windows else 1900) * MB, "files": beats},
        "torch-nvidia": {"unpacked": (3000 if system is Windows else 4000) * MB, "files": torch("cu130", system)},
        "torch-cpu": {"unpacked": (500 if system is Windows else 700) * MB, "files": torch("cpu", system)},
    }
    print(system.__name__)
    for name, part in parts.items():
        print(f"{name}: {len(part['files'])} files, {sum(f['size'] for f in part['files']) / MB:.0f} MB")
    out = ROOT / "crates/djc-jobs" / system.out
    out.write_text(json.dumps(parts, indent=1) + "\n", encoding="utf8", newline="\n")


def main():
    uvr = github("Anjok07/ultimatevocalremovergui", f"v{UVR}")
    for system in (Windows, Linux):
        write(system, uvr)


if __name__ == "__main__":
    main()
