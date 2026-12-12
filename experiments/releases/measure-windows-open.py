"""Measure a titled native window and memory on Windows with isolated profiles."""
import argparse
import csv
import ctypes
import json
import os
from pathlib import Path
import random
import subprocess
import tempfile
import time

import psutil

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument('--baseline', type=Path, required=True)
parser.add_argument('--candidate', type=Path, required=True)
parser.add_argument('--fixtures', type=Path, required=True)
parser.add_argument('--output', type=Path, required=True)
parser.add_argument('--runs', type=int, default=5)
args = parser.parse_args()
variants = {'v0.2.9': args.baseline.resolve(), 'PR #23': args.candidate.resolve()}
fixtures = args.fixtures.resolve()

def window_for(pid, title):
    found = []
    @ctypes.WINFUNCTYPE(ctypes.c_bool, ctypes.c_void_p, ctypes.c_void_p)
    def visit(hwnd, _):
        owner = ctypes.c_ulong()
        ctypes.windll.user32.GetWindowThreadProcessId(hwnd, ctypes.byref(owner))
        if owner.value == pid and ctypes.windll.user32.IsWindowVisible(hwnd):
            label = ctypes.create_unicode_buffer(256)
            ctypes.windll.user32.GetWindowTextW(hwnd, label, len(label))
            if title in label.value:
                found.append(hwnd)
        return True
    ctypes.windll.user32.EnumWindows(visit, None)
    return next(iter(found), None)

cases = [(name, mode, i) for name in variants for mode in ('ordinary', 'dense', 'restore-five') for i in range(args.runs)]
random.Random(912).shuffle(cases)
args.output.parent.mkdir(parents=True, exist_ok=True)
with args.output.open('w', newline='', encoding='utf-8') as stream:
    writer = csv.writer(stream)
    writer.writerow(('variant', 'fixture', 'run', 'visible_window_ms', 'working_set_bytes', 'private_bytes'))
    for name, mode, index in cases:
        binary = variants[name]
        with tempfile.TemporaryDirectory(prefix='fmv-release-bench-') as temp:
            tmp = Path(temp)
            if mode == 'restore-five':
                tabs = []
                for n in range(5):
                    path = tmp / f'notes-{n}.md'
                    path.write_bytes((fixtures / 'gfm-math-images-100k.md').read_bytes())
                    tabs.append({'path':str(path),'scroll':300})
                profile = tmp / 'FastMarkdownViewer'
                profile.mkdir()
                (profile / 'state.json').write_text(json.dumps({'windows':[{'tabs':tabs,'active':2}]}))
                command_args, title = [], 'notes-2.md'
            else:
                path = fixtures / ('stress-2m.md' if mode == 'dense' else 'ordinary-5k.md')
                command_args, title = [str(path)], path.name
            flags = subprocess.STARTUPINFO()
            flags.dwFlags |= subprocess.STARTF_USESHOWWINDOW
            flags.wShowWindow = 4  # Preserve focus in the foreground application.
            start = time.perf_counter()
            process = subprocess.Popen([str(binary), *command_args], env=dict(os.environ, APPDATA=temp),
                                       startupinfo=flags, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            try:
                while not (window := window_for(process.pid, title)):
                    if process.poll() is not None or time.perf_counter() - start > 20:
                        raise RuntimeError(f'No titled window for {name} {mode}')
                    time.sleep(.01)
                elapsed = (time.perf_counter() - start)*1000
                time.sleep(1.5)
                memory = psutil.Process(process.pid).memory_info()
                writer.writerow((name, mode, index+1, elapsed, memory.wset, memory.private))
                stream.flush()
                ctypes.windll.user32.PostMessageW(ctypes.c_void_p(window), 0x10, 0, 0)
                process.wait(timeout=5)
            finally:
                if process.poll() is None:
                    process.terminate()
                    process.wait(timeout=5)
            print(name, mode, index+1, flush=True)
