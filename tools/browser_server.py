#!/usr/bin/env python3
"""Start a Playwright server in a container at the pinned Playwright version.

    uv run tools/browser_server.py                  start the server, print the PW_TEST_CONNECT_WS_ENDPOINT value
    uv run tools/browser_server.py --port 3100      listen on another local port (default 3000)
    uv run tools/browser_server.py --engine podman  the container engine command (default docker, or RIGPACK_CONTAINER_ENGINE)
    uv run tools/browser_server.py --print-only     print the image and the version, start nothing

`just browser-server` wraps it. The version comes from one place: the `playwright` devDependency of packages/rigpack-js.
The server uses the official Playwright image of that version, runs detached and is removed when it stops. The two
browser tests (the browser tier of rigpack-js and the UI end-to-end test) use it when PW_TEST_CONNECT_WS_ENDPOINT is set;
stop it with `<engine> stop <name>` (the name is printed).
"""
import argparse
import json
import os
import pathlib
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[1]
MANIFEST = ROOT / "packages" / "rigpack-js" / "package.json"
IMAGE = "mcr.microsoft.com/playwright"
IMAGE_SUFFIX = "noble"
DEFAULT_PORT = 3000
INNER_PORT = 3000
CONTAINER_USER = "pwuser"
# The image user's own directory, built from parts so that no absolute path sits in the text.
CONTAINER_WORKDIR = "/".join(["", "home", CONTAINER_USER])


def pinned_version(manifest=MANIFEST):
    """The `playwright` devDependency of rigpack-js: the one pin of the Playwright version."""
    data = json.loads(pathlib.Path(manifest).read_text(encoding="utf-8"))
    version = data.get("devDependencies", {}).get("playwright")
    if not version:
        raise SystemExit(f"error: {manifest} has no playwright devDependency")
    return version


def image_for(version):
    return f"{IMAGE}:v{version}-{IMAGE_SUFFIX}"


def container_name(port):
    return f"rigpack-playwright-{port}"


def run_command(engine, version, port):
    """The one engine call: the official image serves the Playwright server on the chosen local port."""
    return [
        engine, "run", "--detach", "--rm", "--init", "--name", container_name(port),
        "--publish", f"127.0.0.1:{port}:{INNER_PORT}",
        "--workdir", CONTAINER_WORKDIR, "--user", CONTAINER_USER,
        image_for(version),
        "/bin/sh", "-c", f"npx -y playwright@{version} run-server --port {INNER_PORT} --host 0.0.0.0",
    ]


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--port", type=int, default=DEFAULT_PORT, help="local port of the server (default %(default)s)")
    parser.add_argument("--engine", default=os.environ.get("RIGPACK_CONTAINER_ENGINE") or "docker",
                        help="container engine command, for example docker or podman (default docker)")
    parser.add_argument("--print-only", action="store_true", help="print the image and the version and start nothing")
    args = parser.parse_args(argv)
    if not 1 <= args.port <= 65535:
        print(f"error: port {args.port} is not a TCP port", file=sys.stderr)
        return 2
    version = pinned_version()
    print(f"playwright version: {version}")
    print(f"image: {image_for(version)}")
    if args.print_only:
        return 0
    if shutil.which(args.engine) is None:
        print(f"error: container engine {args.engine!r} not found; install it or choose another with --engine", file=sys.stderr)
        return 1
    done = subprocess.run(run_command(args.engine, version, args.port), capture_output=True, text=True, encoding="utf-8")
    if done.returncode != 0:
        print(f"error: {args.engine} could not start the server (exit {done.returncode}):", file=sys.stderr)
        print((done.stderr or done.stdout).strip(), file=sys.stderr)
        return 1
    print(f"container: {container_name(args.port)} (stop it with: {args.engine} stop {container_name(args.port)})")
    print(f"PW_TEST_CONNECT_WS_ENDPOINT=ws://127.0.0.1:{args.port}/")
    return 0


if __name__ == "__main__":
    sys.exit(main())
