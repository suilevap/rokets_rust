#!/usr/bin/env python3
"""Runs the AI player (`--autoplay`) on the campaign maps, one at a time under
xvfb, and writes a markdown table of how each went.

    tools/autoplay_campaign.py --out report.md [--secs 120] [--maps A,B,C]
                               [--bin target/debug/tilerider] [--fast]

The maps are those of the menu's Campaign tab (`assets/Maps/MapList.xml`,
`Singleplayer`, in order). Each run prints one line,

    AUTOPLAY map=Escort result=won|lost|timeout|error secs=123.4 deaths=2 objectives=3/7

(see `src/autoplay.rs`); a run that prints none (a crash, or killed by the
wall-clock limit) is `crash` / `killed`. The table is rewritten after every
map, so a long run can be looked at while it goes. Software rendering runs at
about 12 fps, so a map takes up to its `--secs` of game time in real time
(less with `--fast`).
"""

import argparse
import os
import re
import subprocess
import sys
import time
import xml.etree.ElementTree as ET

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
LINE = re.compile(r"^AUTOPLAY (.*)$", re.M)


def campaign_maps():
    tree = ET.parse(os.path.join(ROOT, "assets", "Maps", "MapList.xml"))
    return [i.text for i in tree.getroot().find(".//Singleplayer").findall("Item")]


def run_map(args, name):
    cmd = [
        "xvfb-run", "-a", "-s", "-screen 0 800x480x24",
        "timeout", str(args.wall),
        args.bin, "-m", name, "--autoplay", "--autoplay-secs", str(args.secs),
    ]
    if args.fast:
        cmd.append("--autoplay-fast")
    env = dict(os.environ)
    env.setdefault("RUST_LOG", "warn")
    env["BEVY_ASSET_ROOT"] = ROOT
    env.setdefault("VK_ICD_FILENAMES", "/usr/share/vulkan/icd.d/lvp_icd.json")
    started = time.time()
    proc = subprocess.run(cmd, cwd=ROOT, env=env, capture_output=True, text=True)
    wall = time.time() - started
    if args.log_dir:
        os.makedirs(args.log_dir, exist_ok=True)
        with open(os.path.join(args.log_dir, name + ".log"), "w") as f:
            f.write(proc.stdout + "\n---- stderr ----\n" + proc.stderr)
    found = LINE.findall(proc.stdout)
    if found:
        fields = dict(kv.split("=", 1) for kv in found[-1].split() if "=" in kv)
    else:
        fields = {"result": "killed" if proc.returncode == 124 else "crash"}
    fields["wall"] = "%.0f" % wall
    return fields


def table(rows):
    out = ["| map | result | secs | deaths | objectives | wall s |", "|---|---|---|---|---|---|"]
    for name, f in rows:
        out.append("| %s | %s | %s | %s | %s | %s |" % (
            name, f.get("result", "?"), f.get("secs", "-"), f.get("deaths", "-"),
            f.get("objectives", "-"), f.get("wall", "-")))
    return "\n".join(out) + "\n"


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("--out", required=True, help="where the markdown table is written")
    p.add_argument("--secs", type=float, default=120, help="game seconds a map is given (default 120)")
    p.add_argument("--maps", help="comma-separated maps instead of the whole campaign")
    p.add_argument("--bin", default=os.path.join(ROOT, "target", "debug", "tilerider"))
    p.add_argument("--fast", action="store_true", help="pass --autoplay-fast")
    p.add_argument("--wall", type=int, default=400, help="wall-clock limit of a map, s (default 400)")
    p.add_argument("--log-dir", help="keep each run's stdout and stderr here")
    args = p.parse_args()

    maps = args.maps.split(",") if args.maps else campaign_maps()
    rows = []
    for name in maps:
        fields = run_map(args, name)
        rows.append((name, fields))
        print("%-18s %s" % (name, " ".join("%s=%s" % kv for kv in fields.items())), file=sys.stderr, flush=True)
        with open(args.out, "w") as f:
            f.write(table(rows))
    won = sum(1 for _, f in rows if f.get("result") == "won")
    print("%d of %d won" % (won, len(rows)), file=sys.stderr)


if __name__ == "__main__":
    main()
