#!/usr/bin/env python3
"""Analyze a folder of ROMs with the plugin, and compare runs.

    tools/corpus.py run ROMS OUT.jsonl [--plugin PATH] [--jobs N] [--match TEXT] [--limit N]
    tools/corpus.py summary OUT.jsonl
    tools/corpus.py compare BEFORE.jsonl AFTER.jsonl

`run` loads every ROM in a headless Binary Ninja with only the given plugin (by default the
release build), and writes one JSON line per ROM: whether the "Gameboy ROM" view opened it,
the analysis time, the number of functions and of functions that do not return, the
dispatchers and dispatch tables found, table targets that look like junk, and the bank switch
helpers found (selectors, far calls, calls through a register) and far calls followed. Each worker
process analyzes a batch of ROMs; a batch that crashes or times out is run again one ROM at a
time, so one bad ROM costs only its own result.

Binary Ninja is found through BN_INSTALL_DIR (the folder holding `python/binaryninja`) and its
license in ~/.binaryninja/license.dat, or --binaryninja and --license.

A target is counted as junk when decoding from it reaches an opcode that does not exist before
a return, a jump, or a call to a dispatcher (after which a table follows). It is a rough check:
real code never contains those opcodes, but junk does not always reach one.
"""

import argparse
import json
import os
import shutil
import struct
import subprocess
import sys
import tempfile
import time
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
BATCH = 16
INVALID = {0xD3, 0xDB, 0xDD, 0xE3, 0xE4, 0xEB, 0xEC, 0xED, 0xF4, 0xFC, 0xFD}
# ret, reti, jp, jr, jp (hl)
ENDS = {0xC9, 0xD9, 0xC3, 0x18, 0xE9}


# Worker: runs inside a process with Binary Ninja on its path


def has_metadata(function, key):
    try:
        return function.query_metadata(key) is not None
    except KeyError:
        return False


def is_dispatcher(function):
    return has_metadata(function, "gameboy.dispatcher")


def looks_like_junk(view, address, dispatchers):
    for _ in range(64):
        data = view.read(address, 3)
        if not data:
            return False
        op = data[0]
        if op in INVALID:
            return True
        if op in ENDS:
            return False
        if op & 0xC7 == 0xC7 and (op & 0x38) in dispatchers:
            return False
        if op == 0xCD and len(data) == 3 and int.from_bytes(data[1:], "little") in dispatchers:
            return False
        address += view.get_instruction_length(address) or 1
    return False


def table_targets(view, table, count):
    entries = struct.unpack("<%dH" % count, view.read(table, 2 * count))
    for entry in entries:
        if 0x4000 <= entry < 0x8000:
            if table < 0x4000 or 0x8000 <= table < 0x10000:
                continue  # no known bank, the plugin makes no function either
            yield table & ~0xFFFF | entry
        else:
            yield entry


def analyze(bn, path):
    header = path.read_bytes()[:0x150]
    result = {
        "rom": path.name,
        "cartridge_type": header[0x147] if len(header) > 0x147 else None,
    }
    start = time.monotonic()
    view = bn.load(str(path))
    if view is None:
        result["error"] = "not loaded"
        return result
    try:
        result["view"] = view.view_type
        result["seconds"] = round(time.monotonic() - start, 2)
        functions = list(view.functions)
        result["functions"] = len(functions)
        result["noreturn"] = sum(1 for f in functions if not f.can_return.value)
        dispatchers = {f.start for f in functions if is_dispatcher(f)}
        result["dispatchers"] = sorted(dispatchers)
        tables = [
            (var.address, var.type.count)
            for var in view.data_vars.values()
            if str(var.type).startswith("void*[")
        ]
        result["tables"] = len(tables)
        result["entries"] = sum(count for _, count in tables)
        targets = sorted({t for table, count in tables for t in table_targets(view, table, count)})
        junk = [t for t in targets if looks_like_junk(view, t, dispatchers)]
        result["targets"] = len(targets)
        result["junk"] = len(junk)
        result["junk_examples"] = junk[:10]
        for key in ("selects_bank", "far_call", "calls_through"):
            result[key] = sum(1 for f in functions if has_metadata(f, f"gameboy.{key}"))
        # Function tags are (architecture, address, tag)
        result["far_calls_followed"] = sum(
            1 for f in functions for _, _, tag in f.tags if tag.type.name == "Far call"
        )
    finally:
        view.file.close()
    return result


def worker(paths):
    import binaryninja as bn

    bn._init_plugins()
    for path in paths:
        try:
            result = analyze(bn, Path(path))
        except Exception as error:  # a broken ROM must not stop the batch
            result = {"rom": Path(path).name, "error": repr(error)}
        print("RESULT " + json.dumps(result), flush=True)


# Driver


def environment(args, user_dir):
    install = Path(args.binaryninja or os.environ.get("BN_INSTALL_DIR", "")).expanduser()
    if not (install / "python" / "binaryninja").is_dir():
        sys.exit("set BN_INSTALL_DIR or --binaryninja to the Binary Ninja install folder")
    license_file = Path(args.license).expanduser()
    if not license_file.is_file():
        sys.exit(f"no license at {license_file}; pass --license")
    plugins = user_dir / "plugins"
    plugins.mkdir(parents=True)
    shutil.copy(license_file, user_dir / "license.dat")
    shutil.copy(Path(args.plugin).expanduser(), plugins)
    env = dict(os.environ)
    env["BN_USER_DIRECTORY"] = str(user_dir)
    env["PYTHONPATH"] = str(install / "python")
    return env


def text(output):
    return output.decode(errors="replace") if isinstance(output, bytes) else output or ""


def run_batch(paths, env, timeout):
    """Analyzes `paths` in one process. Returns the results it gave before ending, and why it
    ended early if it did."""
    try:
        done = subprocess.run(
            [sys.executable, __file__, "_worker", *map(str, paths)],
            env=env,
            capture_output=True,
            timeout=timeout,
        )
        output, failure = text(done.stdout), f"exit code {done.returncode}"
        stderr = text(done.stderr)
    except subprocess.TimeoutExpired as expired:
        output, failure = text(expired.stdout), f"timed out after {timeout}s"
        stderr = text(expired.stderr)
    lines = [line for line in stderr.splitlines() if line.strip()]
    if lines:
        failure += ": " + " | ".join(lines[-3:])[-300:]
    results = [json.loads(line[7:]) for line in output.splitlines() if line.startswith("RESULT ")]
    return results, failure


def run_paths(paths, env, timeout):
    results, failure = run_batch(paths, env, timeout * len(paths))
    if len(results) == len(paths) or len(paths) == 1:
        if not results:
            return [{"rom": paths[0].name, "error": failure}]
        return results
    # Something in the batch crashed or hung: run each ROM it did not finish on its own
    finished = {r["rom"] for r in results}
    for path in paths:
        if path.name not in finished:
            results += run_paths([path], env, timeout)
    return results


def run(args):
    roms = sorted(p for p in Path(args.roms).expanduser().iterdir() if p.suffix.lower() in (".gb", ".gbc"))
    if args.match:
        roms = [p for p in roms if args.match.lower() in p.name.lower()]
    if args.limit:
        roms = roms[: args.limit]
    batches = [roms[i : i + BATCH] for i in range(0, len(roms), BATCH)]
    out = Path(args.out)
    with tempfile.TemporaryDirectory() as temp, out.open("w") as file:
        env = environment(args, Path(temp) / "user")
        done = 0
        with ThreadPoolExecutor(args.jobs) as pool:
            for results in pool.map(lambda b: run_paths(b, env, args.timeout), batches):
                for result in results:
                    file.write(json.dumps(result) + "\n")
                file.flush()
                done += len(results)
                print(f"\r{done}/{len(roms)}", end="", file=sys.stderr, flush=True)
    print(file=sys.stderr)
    summary(argparse.Namespace(results=args.out))


def load(path):
    return {r["rom"]: r for r in map(json.loads, Path(path).read_text().splitlines())}


def summary(args):
    results = load(args.results).values()
    errors = [r for r in results if "error" in r]
    opened = [r for r in results if r.get("view") == "Gameboy ROM"]
    print(f"{len(results)} ROMs: {len(opened)} opened as Gameboy ROM, {len(errors)} errors")
    for r in errors:
        print(f"  error {r['rom']}: {r['error']}")
    if not opened:
        return
    total = lambda key: sum(r.get(key, 0) for r in opened)
    print(f"functions {total('functions')}, does not return {total('noreturn')}")
    with_dispatchers = [r for r in opened if r.get("dispatchers")]
    print(
        f"dispatchers in {len(with_dispatchers)} ROMs, tables {total('tables')}, "
        f"entries {total('entries')}, targets {total('targets')}, junk {total('junk')}"
    )
    print(
        f"helpers: selectors {total('selects_bank')}, far calls {total('far_call')}, "
        f"calls through {total('calls_through')}, far calls followed {total('far_calls_followed')}"
    )
    slowest = sorted(opened, key=lambda r: -r.get("seconds", 0))[:5]
    print("slowest: " + ", ".join(f"{r['rom']} {r['seconds']}s" for r in slowest))
    junky = sorted((r for r in opened if r.get("junk")), key=lambda r: -r["junk"])[:10]
    for r in junky:
        print(f"  junk {r['junk']}/{r['targets']} {r['rom']} e.g. {[hex(a) for a in r['junk_examples'][:3]]}")


def compare(args):
    before, after = load(args.before), load(args.after)
    for rom in sorted(before.keys() - after.keys()):
        print(f"only before: {rom}")
    for rom in sorted(after.keys() - before.keys()):
        print(f"only after: {rom}")
    changes = []
    for rom in sorted(before.keys() & after.keys()):
        b, a = before[rom], after[rom]
        if ("error" in b) != ("error" in a):
            print(f"error {'gone' if 'error' in b else 'new'}: {rom}: {b.get('error') or a.get('error')}")
            continue
        if "error" in a:
            continue
        if b.get("dispatchers") != a.get("dispatchers"):
            print(f"dispatchers {rom}: {b.get('dispatchers')} -> {a.get('dispatchers')}")
        changes.append((rom, b.get("functions", 0), a.get("functions", 0), b.get("junk", 0), a.get("junk", 0)))
    grown = sum(1 for c in changes if c[2] > c[1])
    shrunk = sorted((c for c in changes if c[2] < c[1]), key=lambda c: c[2] - c[1])
    print(f"functions: {sum(c[1] for c in changes)} -> {sum(c[2] for c in changes)}; "
          f"more in {grown} ROMs, fewer in {len(shrunk)}")
    print(f"junk: {sum(c[3] for c in changes)} -> {sum(c[4] for c in changes)}")
    common = [rom for rom, *_ in changes]
    for key in ("selects_bank", "far_call", "calls_through", "far_calls_followed"):
        print(f"{key}: {sum(before[r].get(key, 0) for r in common)} -> "
              f"{sum(after[r].get(key, 0) for r in common)}")
    gained = sorted(changes, key=lambda c: c[1] - c[2])[:10]
    for rom, b, a, _, _ in gained:
        if a > b:
            print(f"  more functions {rom}: {b} -> {a}")
    for rom, b, a, _, _ in shrunk[:15]:
        print(f"  fewer functions {rom}: {b} -> {a}")


def main():
    if len(sys.argv) > 1 and sys.argv[1] == "_worker":
        worker(sys.argv[2:])
        return
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    run_parser = commands.add_parser("run", help="analyze every ROM in a folder")
    run_parser.add_argument("roms")
    run_parser.add_argument("out")
    run_parser.add_argument("--plugin", default=str(REPO / "target/release/libgameboy.so"))
    run_parser.add_argument("--binaryninja")
    run_parser.add_argument("--license", default="~/.binaryninja/license.dat")
    run_parser.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) - 2))
    run_parser.add_argument("--timeout", type=int, default=120, help="seconds per ROM")
    run_parser.add_argument("--match", help="only ROMs whose name contains this")
    run_parser.add_argument("--limit", type=int, help="only the first N ROMs")
    summary_parser = commands.add_parser("summary", help="summarize a run")
    summary_parser.add_argument("results")
    compare_parser = commands.add_parser("compare", help="compare two runs")
    compare_parser.add_argument("before")
    compare_parser.add_argument("after")
    args = parser.parse_args()
    {"run": run, "summary": summary, "compare": compare}[args.command](args)


if __name__ == "__main__":
    main()
