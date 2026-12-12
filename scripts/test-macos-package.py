#!/usr/bin/env python3
"""Exercise LaunchServices open events and persistence in the extracted shipping app.

Run only on an isolated macOS test account/CI worker: its FMV profile must not exist.
Native keyboard acceptance additionally requires accessibility permission for osascript.
"""
import json
from pathlib import Path
import plistlib
import subprocess
import sys
import tempfile
import time

archive = Path(sys.argv[1]).resolve()
profile = Path.home() / 'Library/Application Support/FastMarkdownViewer/state.json'
if profile.exists():
    raise SystemExit('Use an isolated test account: an existing viewer profile will not be replaced.')

def wait_for(predicate, description):
    deadline = time.monotonic() + 30
    while time.monotonic() < deadline:
        if predicate():
            return
        time.sleep(0.2)
    raise RuntimeError(f'Timed out: {description}')

with tempfile.TemporaryDirectory(prefix='fmv-package-') as work:
    work = Path(work).resolve()
    subprocess.run(['ditto', '-x', '-k', str(archive), str(work)], check=True)
    bundle = next(work.glob('*/FastMarkdownViewer.app'))
    info = plistlib.loads((bundle / 'Contents/Info.plist').read_bytes())
    assert info['LSMinimumSystemVersion'] == '15.0'
    assert info['CFBundleDocumentTypes'][0]['CFBundleTypeRole'] == 'Viewer'
    assert info['CFBundleIconFile'] == 'AppIcon.icns'
    icon = bundle / 'Contents/Resources' / info['CFBundleIconFile']
    iconset = work / 'extracted.iconset'
    subprocess.run(['iconutil', '-c', 'iconset', '-o', str(iconset), str(icon)], check=True)
    for nominal in [16, 32, 128, 256, 512]:
        for density in [1, 2]:
            suffix = '@2x' if density == 2 else ''
            png = (iconset / f'icon_{nominal}x{nominal}{suffix}.png').read_bytes()
            assert png[:8] == b'\x89PNG\r\n\x1a\n'
            assert int.from_bytes(png[16:20], 'big') == nominal * density
            assert int.from_bytes(png[20:24], 'big') == nominal * density
    print('Bundle icon: all ten native standard/Retina representations verified.', flush=True)
    binary = bundle / 'Contents/MacOS/FastMarkdownViewer'
    subprocess.run(['codesign', '--verify', '--strict', str(bundle)], check=True)
    subprocess.run(['/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister', '-f', str(bundle)], check=True)
    accented = work / '\u00c1rea fiscal'
    accented.mkdir()
    first = accented / '\u00c9dition 日本語 中文 with spaces.md'
    second = work / 'Second 한국어.markdown'
    third = work / 'Dialog document.md'
    first.write_text('# First\n\nHello from Finder.\n' * 80)
    second.write_text('# Second\n\nA second document.')
    third.write_text('# Dialog document\n\nOpened using Cmd+O.')

    def keys(script):
        script = script.replace('\n', '\ndelay 1\n')
        subprocess.run(['osascript', '-e', 'tell application "System Events"\n'
                        'tell process "FastMarkdownViewer"\nset frontmost to true\ndelay 1\n' + script +
                        '\nend tell\nend tell'], check=True, timeout=20)
        time.sleep(2)

    def running():
        return subprocess.run(['pgrep', '-f', str(binary)], stdout=subprocess.DEVNULL).returncode == 0

    def ready(document):
        # A process can exist while fonts and the first UI frame are still loading.
        # This title is set by the viewer after restoration/opening reaches its UI.
        def has_document_window():
            result = subprocess.run(['osascript', '-e',
                'tell application "System Events" to tell process "FastMarkdownViewer" '
                'to get name of every window'], capture_output=True, text=True, timeout=5)
            return result.returncode == 0 and document.name + ' — FastMarkdownViewer' in result.stdout
        wait_for(has_document_window, f'rendered document window: {document.name}')
        time.sleep(1)
        print(f'Ready: {document.name}', flush=True)

    def capture(name='macos-package'):
        try:
            subprocess.run(['screencapture', '-x', f'target/evidence/{name}.png'], timeout=5)
        except subprocess.TimeoutExpired:
            print('Desktop screenshot unavailable; behavioral assertions still apply.')

    def quit_and_read():
        capture()
        subprocess.run(['osascript', '-e', f'tell application "{bundle}" to quit'], check=True, timeout=30)
        wait_for(lambda: not running(), 'normal application exit')
        wait_for(profile.exists, 'saved session')
        return json.loads(profile.read_text())

    try:
        # LaunchServices sends an open-documents event, not command-line arguments.
        subprocess.run(['open', '-a', str(bundle), str(first)], check=True)
        wait_for(running, 'Finder launch')
        ready(first)
        subprocess.run([str(binary), second.name, second.name], cwd=work, check=True, timeout=20)
        ready(second)
        subprocess.run(['open', '-a', str(bundle), str(second), str(first)], check=True)
        time.sleep(3)
        state = quit_and_read()
        assert len(state['windows']) == 1, state
        tabs = state['windows'][0]['tabs']
        assert [tab['path'] for tab in tabs] == [str(first), str(second)], state
        assert state['windows'][0]['active'] == 0, state

        # Seed known preferences and verify the actual packaged app restores them.
        state.update(theme='SolarizedDark', zoom=1.25, automatic_images=False, word_wrap=False)
        state['windows'][0]['outline'] = False
        profile.write_text(json.dumps(state))
        subprocess.run(['open', '-a', str(bundle)], check=True)
        wait_for(running, 'bare launch')
        ready(first)
        keys('keystroke "f" using command down')
        capture('macos-find-open')
        keys('keystroke "Finder"')
        capture('macos-find-typed')
        keys('keystroke "a" using command down\nkeystroke "c" using command down')
        copied = subprocess.check_output(['pbpaste'], text=True)
        assert copied == 'Finder', f'Native Find clipboard contained {copied!r}'
        query = '中文 日本語 한국어 हिन्दी ภาษาไทย'
        subprocess.run(['pbcopy'], input=query, text=True, check=True)
        keys('keystroke "v" using command down')
        capture('macos-multilingual-find')
        keys('keystroke "a" using command down\nkeystroke "c" using command down')
        assert subprocess.check_output(['pbpaste'], text=True) == query
        keys('key code 53')  # Escape returns focus to the document.
        keys('keystroke "o" using command down')
        time.sleep(2)
        keys('keystroke "g" using {command down, shift down}')
        subprocess.run(['pbcopy'], input=str(third), text=True, check=True)
        keys('keystroke "v" using command down\nkey code 36')
        time.sleep(1)
        keys('key code 36')
        time.sleep(2)
        restored = quit_and_read()
        for key in ['theme', 'zoom', 'automatic_images', 'word_wrap']:
            assert restored[key] == state[key], (key, restored)
        assert [tab['path'] for tab in restored['windows'][0]['tabs']] == [str(first), str(second), str(third)]
        assert not restored['windows'][0]['outline']
        # An OS quit request must also leave a native modal file chooser cleanly.
        subprocess.run(['open', '-a', str(bundle)], check=True)
        wait_for(running, 'modal-exit launch')
        ready(third)
        keys('keystroke "o" using command down')
        time.sleep(2)
        modal_exit = quit_and_read()
        assert [tab['path'] for tab in modal_exit['windows'][0]['tabs']] == [str(first), str(second), str(third)]
        print('PASS: extracted app signature, Finder launch, command-line handoff, Unicode paths, tab deduplication, normal/modal quit, session and preference restoration, native Find/clipboard and Cmd+O file dialog')
    finally:
        if running():
            # Preserve the actual desktop on failure as well as the renderer fixture.
            capture()
            subprocess.run(['osascript', '-e', f'tell application "{bundle}" to quit'], timeout=30)
            wait_for(lambda: not running(), 'test process cleanup')
        profile.unlink(missing_ok=True)
