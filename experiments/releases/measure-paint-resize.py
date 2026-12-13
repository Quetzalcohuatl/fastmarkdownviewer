"""Run native first-paint and resize probes in separate, interleaved processes."""
import argparse
import csv
import hashlib
import os
import random
import subprocess
from pathlib import Path

FIXTURES = ("ordinary-5k.md", "gfm-math-images-100k.md", "stress-2m.md")
MARKER = "Architecture fixture"
RESIZES = 6


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--baseline", type=Path)
    parser.add_argument("--candidate", type=Path, required=True)
    parser.add_argument("--fixtures", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--fixture", action="append", choices=FIXTURES)
    parser.add_argument("--mode", choices=("settled", "rapid", "rapid-end"), default="settled")
    args = parser.parse_args()

    binaries = {"candidate": args.candidate.resolve()}
    if args.baseline is not None:
        binaries = {"baseline": args.baseline.resolve(), **binaries}
    fixtures = {name: (args.fixtures / name).resolve() for name in (args.fixture or FIXTURES)}
    count = RESIZES if args.mode == "settled" else 22
    hashes = {path: hashlib.sha256(path.read_bytes()).hexdigest()
              for path in [*binaries.values(), *fixtures.values()]}
    jobs = [(variant, fixture, run)
            for variant in binaries for fixture in fixtures for run in range(1, args.runs + 1)]
    random.Random(20261212).shuffle(jobs)
    args.output.parent.mkdir(parents=True, exist_ok=True)
    with args.output.open("w", newline="", encoding="utf-8") as output:
        writer = csv.writer(output)
        writer.writerow([
            "variant", "fixture", "run", "binary_sha256", "fixture_sha256", "renderer",
            "operation", "sample", "width_points", "readback_ms", "viewer_ui_ms",
            "width_pixels", "height_pixels",
        ])
        for variant, fixture, run in jobs:
            binary, source = binaries[variant], fixtures[fixture]
            command = [str(binary), str(source), MARKER, str(count)]
            if args.mode != "settled":
                command.append(args.mode)
            result = subprocess.run(
                command,
                capture_output=True, text=True, timeout=60, check=True,
                env=dict(os.environ, FMV_GRAPHICS="auto"),
            )
            renderer = next(
                line.removeprefix("FMV_RENDERER=") for line in result.stderr.splitlines()
                if line.startswith("FMV_RENDERER=")
            )
            samples = [line.split(",")[1:] for line in result.stdout.splitlines()
                       if line.startswith("PAINT,")]
            if len(samples) != 1 + count:
                raise RuntimeError(f"missing paint samples for {variant}/{fixture}/{run}: {result.stdout}")
            for sample in samples:
                writer.writerow([variant, fixture, run, hashes[binary], hashes[source], renderer, *sample])
            output.flush()
    print(f"Recorded {len(jobs)} processes with {1 + count} readbacks each.")


if __name__ == "__main__":
    main()
