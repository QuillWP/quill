#!/usr/bin/env python3
"""Run the overnight fuzzing campaign; retain logs and a live report."""
import argparse
import concurrent.futures
import datetime as dt
import hashlib
import json
import os
from pathlib import Path
import re
import signal
import struct
import subprocess
import threading
import time
import zipfile

ROOT = Path(__file__).resolve().parents[1]
TARGETS = ['character_styles', 'native', 'clipboard', 'docx', 'rtf', 'html', 'odt', 'markdown', 'zip', 'xml', 'images', 'settings', 'merge_data', 'editing', 'sections', 'sources', 'numbering', 'list_editing', 'pagination', 'print_merge']
# Share of the time for the targets that read whole documents; the rest split a quarter.
DOCUMENT_TARGETS = TARGETS[:8]
LIMIT = 262144

def budgets(hours, chosen=None):
    """Seconds per target. Three run at a time, so the campaign has hours * 3 to share.
    Chosen targets share it evenly."""
    if chosen:
        each = int(hours * 3 * 3600 / len(chosen)) if hours else 10800
        return {target: each for target in chosen}
    if hours is None:
        return {target: 10800 for target in TARGETS}
    total = hours * 3 * 3600
    light = [t for t in TARGETS if t not in DOCUMENT_TARGETS]
    out = {t: int(total * 0.75 / len(DOCUMENT_TARGETS)) for t in DOCUMENT_TARGETS}
    out.update({t: int(total * 0.25 / len(light)) for t in light})
    return out

def now():
    return dt.datetime.now().astimezone().isoformat(timespec='seconds')

def seed(*, generated_only=False):
    base = ROOT / 'fuzz/corpus'
    for target in TARGETS:
        (base / target).mkdir(parents=True, exist_ok=True)
    def add(target, data):
        if 0 < len(data) <= LIMIT:
            (base / target / hashlib.sha256(data).hexdigest()).write_bytes(data)
    samples = Path(os.environ.get('QUILL_TEST_CASES', ROOT / 'tests/cases'))
    if not generated_only and not samples.is_dir():
        raise RuntimeError(f'Missing sample directory: {samples}. Set QUILL_TEST_CASES to a folder of sample documents.')
    xml_archives = 0
    other_clips = 0
    for folder, _, names in (() if generated_only else os.walk(samples)):
        for name in names:
            if name.startswith(('._', '~$')):
                continue
            path = Path(folder) / name
            ext = path.suffix.lower()
            try:
                if path.stat().st_size > LIMIT:
                    continue
                target = {'.docx':'docx', '.rtf':'rtf', '.odt':'odt', '.fodt':'odt', '.html':'html', '.htm':'html', '.png':'images', '.jpg':'images', '.jpeg':'images', '.bmp':'images', '.tif':'images', '.tiff':'images', '.qwp':'native', '.md':'markdown', '.markdown':'markdown'}.get(ext)
                if target:
                    add(target, path.read_bytes())
                if ext in ('.docx', '.odt'):
                    add('zip', path.read_bytes())
                # Clipboard: the pasteboard kinds Quill reads, from the
                # clipboard samples and a share of the other RTF and HTML.
                clipboard = 'Clipboard' in str(path)
                if ext in ('.rtf', '.htm', '.html') and (clipboard or other_clips < 600):
                    other_clips += not clipboard
                    add('clipboard', bytes([0 if ext == '.rtf' else 1]) + path.read_bytes())
                if ext == '.docx':
                    with zipfile.ZipFile(path) as archive:
                        for item in archive.infolist():
                            wanted = (xml_archives < 400 and item.filename in ('word/document.xml', 'word/styles.xml')) or item.filename.startswith('word/media/')
                            if wanted and item.file_size <= LIMIT:
                                add('images' if item.filename.startswith('word/media/') else 'xml', archive.read(item))
                    xml_archives += 1
            except (OSError, ValueError, zipfile.BadZipFile, RuntimeError):
                continue
    for data in [
        bytes([0, 2, 3, 4, 5, 6, 7, 8, 16, 1, 2, 3, 4, 5, 6, 7]),
        bytes([6, 1, 0, 3, 4, 0, 6, 7, 208, 2, 4, 5, 6, 8, 9, 11]),
    ]:
        add('pagination', data)
    for data in [b'\x00\x00\x01\x00', b'\x0f\x00\x01\x00\x00', b'\x39\x01\x00\x00\x01']:
        add('print_merge', data)
    # Print Merge data: a header row and records, tab and comma separated,
    # with quotes, empty fields and ragged rows.
    for data in ['Name\tCity\nAda\tLondon\nGrace\tNew York\n',
                 'Name,City,Note\n"Lovelace, Ada",London,"said ""hi"""\nGrace,,\n',
                 'First\tLast\tAmount\nA\tB\nC\tD\tE\tF\n\n',
                 'name\tNAME\tStraße\nx\ty\tz\n', 'Only\n']:
        add('merge_data', data.encode())
    # Stylesheet and inline CSS go through the existing HTML and clipboard readers.
    for sheet, body in [
        ('p.note { color: #336699; font-weight: bold } div > p.note { font-style: italic }',
         '<div><p class="note" style="font-family: &quot;Sample; Serif&quot;, serif">Note</p></div>'),
        ('@charset "UTF-8"; @media print { p { color: black } } .note, #aside { margin: 1em }',
         '<section><p id="aside">Aside</p><p class="note">Note</p></section>'),
        ('.group p.note, .group > p { color: #663399; font-size: 1.1em }',
         '<div class="group">' + '<p class="note">Item</p>' * 64 + '</div>'),
    ]:
        page = f'<style>{sheet}</style>{body}'.encode()
        add('html', page)
        add('clipboard', bytes([1]) + page)
    # Markdown the editor makes: headings, emphasis, quotes, lists in quotes.
    for data in ['# Title\n\nSome *text* and **bold**.\n\n> A quote\n>\n> 1. one\n> 2. two\n',
                 '- a\n- b\n  - c\n\n1. x\n2. y\n\n---\n\n`code` [link](x)\n',
                 '> > nested\n>\n> back\n\nplain\n']:
        add('markdown', data.encode())
    # Reference files: one entry each as BibTeX and as RIS, with the fields
    # a source keeps, and a tag and year the readers must not lose.
    for data in ['@book{smith2020,\n  author = {Smith, John and Doe, Jane},\n'
                 '  title = {A Book},\n  year = {2020},\n  publisher = {Press},\n}\n',
                 '@article{dialogue,\n  author = {Plato},\n  title = {Ion},\n'
                 '  journal = {Dialogues},\n  pages = {1--20},\n}\n']:
        add('sources', data.encode())
    for data in ['TY  - JOUR\nAU  - Smith, John\nTI  - A title\nPY  - 2020\n'
                 'DO  - 10.1000/x\nER  - \n',
                 'TY  - BOOK\nAU  - Doe, Jane\nTI  - Another title\nER  - \n']:
        add('sources', data.encode())
    # Numbering definitions as Word writes them: a level text naming the
    # levels above, and a list that restarts one level where it is used.
    for data in ['<w:abstractNum w:abstractNumId="1"><w:lvl w:ilvl="0">'
                 '<w:start w:val="1"/><w:numFmt w:val="decimal"/>'
                 '<w:lvlText w:val="%1."/></w:lvl><w:lvl w:ilvl="1">'
                 '<w:start w:val="1"/><w:numFmt w:val="lowerLetter"/>'
                 '<w:lvlText w:val="%1.%2."/></w:lvl></w:abstractNum>'
                 '<w:num w:numId="1"><w:abstractNumId w:val="1"/></w:num>',
                 '<w:abstractNum w:abstractNumId="2"><w:lvl w:ilvl="0">'
                 '<w:numFmt w:val="upperRoman"/><w:lvlText w:val="%1)"/>'
                 '</w:lvl></w:abstractNum><w:num w:numId="2">'
                 '<w:abstractNumId w:val="2"/><w:lvlOverride w:ilvl="0">'
                 '<w:startOverride w:val="5"/></w:lvlOverride></w:num>']:
        add('numbering', data.encode())
    # Shared outline styles, direct list overrides, list restarts and history.
    for action in range(12):
        add('list_editing', bytes([action, 1, 2]) + bytes([11, 0, 0]))
    add('list_editing', b''.join(bytes(op) for op in [
        (1, 3, 0), (5, 1, 0), (9, 0, 0), (10, 0, 0), (11, 0, 0),
        (0, 4, 2), (3, 2, 7), (4, 2, 0), (6, 1, 0), (11, 0, 0),
    ]))
    # Seed operation programs so the editing target reaches every action
    # before mutation starts, including Undo/Redo and explicit save checks.
    for action in range(13):
        add('editing', bytes([action, 0, 0, 0, 3, 0]) * 4)
    # Section and contents programs: every kind of break, changing a break's
    # kind, contents put in at a point, deletes across breaks, Undo and Redo.
    for action in range(10):
        add('sections', bytes([action, 0, 0, 0, 3, action]) * 4)
    add('sections', b''.join(bytes([action, 0, 1, 1, 2, kind])
                             for action in [0, 2, 1, 2, 6, 7, 3, 2, 8] for kind in [1]))
    # Style programs start by defining a style, so the rest have one to act on.
    define = bytes([0, 0, 0, 31, 5, 0])
    for action in range(19):
        add('character_styles', define + bytes([1, 0, 0, 0, 9, 0]) + bytes([action, 0, 0, 3, 7, 1]) * 3)
    # Link Heading to a style, restyle it while linked, redefine and delete the
    # character style under it, undo all of that, and save.
    add('character_styles', define + bytes([0, 0, 0, 9, 3, 1]) + b''.join(bytes([action, 0, 0, 1, 9, 0])
                                              for action in [10, 16, 18, 3, 1, 5, 13, 13, 14, 17, 15]))
    add('character_styles', define + b''.join(bytes([action, 0, 1, 1, 9, 0])
                                              for action in [1, 6, 10, 3, 13, 14, 9, 12, 5, 15]))
    add('editing', b''.join(bytes([action, 0, 0, 0, 3, 0])
                             for action in [0, 10, 11, 10, 1, 11, 4, 5, 3, 6, 7, 8, 9, 12]))
    # Valid tiny BMP and uncompressed grayscale TIFF, absent from the source collection.
    add('images', b'BM' + struct.pack('<IHHI', 58, 0, 0, 54) + struct.pack('<IiiHHIIiiII', 40, 1, 1, 1, 24, 0, 4, 0, 0, 0, 0) + b'\x00\x00\xff\x00')
    entries = [(256,4,1,1),(257,4,1,1),(258,3,1,8),(259,3,1,1),(262,3,1,1),(273,4,1,122),(278,4,1,1),(279,4,1,1),(277,3,1,1)]
    add('images', b'II*\x00' + struct.pack('<I',8) + struct.pack('<H',len(entries)) + b''.join(struct.pack('<HHII',*entry) for entry in entries) + struct.pack('<I',0) + b'\x80')
    return {target: sum(p.is_file() for p in (base / target).iterdir()) for target in TARGETS}

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--hours', type=float, help='share this many hours between the targets; the default is three hours each')
    parser.add_argument('--targets', help='comma-separated targets to run, sharing the hours evenly; the default is all of them')
    parser.add_argument('--seed-only', action='store_true',
                        help='write the built-in seeds without sample documents or a fuzz run')
    args = parser.parse_args()
    if args.seed_only:
        for target, count in seed(generated_only=True).items():
            print(f'{target}: {count} corpus files')
        return
    chosen = [t for t in args.targets.split(',') if t] if args.targets else None
    unknown = [t for t in chosen or [] if t not in TARGETS]
    if unknown:
        parser.error('unknown targets: ' + ', '.join(unknown))
    seconds = budgets(args.hours, chosen)
    run = ROOT / 'fuzz/runs' / dt.datetime.now().strftime('%Y%m%d-%H%M%S')
    run.mkdir(parents=True)
    (ROOT / 'fuzz/runs/latest.txt').write_text(str(run) + '\n')
    lock = threading.Lock()
    state = {'started':now(), 'phase':'Seeding', 'targets':{t:{'status':'queued'} for t in seconds}}
    def report():
        with lock:
            (run / 'status.json').write_text(json.dumps(state, indent=2) + '\n')
            lines = ['# Quill overnight fuzz report', '', f"Started: {state['started']}", f"Phase: {state['phase']}", '', f'{round(sum(seconds.values()) / 3 / 3600, 1)} hours in all; three concurrent targets, three workers each. AddressSanitizer, debug assertions and overflow checks enabled. Limits: 256 KiB input, 10 seconds per input, 1536 MiB per worker. Failures and unusually slow inputs are retained while testing continues.', '', 'Source snapshot: source.diff and untracked-sources/ (captured before build). Original test documents are read only.', '', '| Target | State | Seconds | Failures | Slow inputs | Latest progress |', '|---|---|---:|---:|---:|---|']
            for target, info in state['targets'].items():
                folder = run / target
                artifacts = sorted((folder / 'artifacts').glob('*')) if folder.exists() else []
                slow = [p for p in artifacts if p.name.startswith('slow-unit-')]
                failures = [p for p in artifacts if p not in slow]
                progress = ''
                log = folder / 'fuzzer.log'
                if log.exists():
                    with log.open('rb') as stream:
                        stream.seek(max(0, log.stat().st_size - 65536))
                        tail = stream.read().decode(errors='replace')
                    matches = re.findall(r'^#\d+.*$', tail, re.M)
                    progress = matches[-1] if matches else tail.strip().split('\n')[-1][:200]
                elapsed = round(info.get('elapsed', time.time()-info['epoch'] if 'epoch' in info else 0))
                lines.append(f"| {target} | {info['status']} | {elapsed} | {len(failures)} | {len(slow)} | {progress.replace('|', '/')} |")
                if failures:
                    lines.extend([''] + [f'- {target} failure: `{p.relative_to(run)}`' for p in failures] + [''])
                if slow:
                    lines.extend([''] + [f'- {target} slow input: `{p.relative_to(run)}`' for p in slow] + [''])
            lines += ['', 'Logs, saved failures and slow inputs are in each target directory. A completed run with no saved failures is not proof of correctness. Failed or interrupted targets are not counted as completed. Reproduce and minimize saved failures before treating them as confirmed bugs; replay slow inputs and measure where their time is spent before treating them as defects.']
            if 'error' in state:
                lines += ['', 'Campaign error: ' + state['error']]
            temp = run / 'report.tmp'
            temp.write_text('\n'.join(lines) + '\n')
            temp.replace(run / 'report.md')
    report()
    try:
        state['seeds'] = seed()
        for target, count in state['seeds'].items():
            if count == 0 and target in seconds:
                raise RuntimeError(f'Empty corpus: {target}')
        with (run / 'source.diff').open('w') as output:
            subprocess.run(['git','diff','HEAD','--binary'], cwd=ROOT, stdout=output, check=True)
        paths = subprocess.check_output(['git','ls-files','--others','--exclude-standard','-z'], cwd=ROOT).split(b'\0')
        import shutil
        for raw in paths:
            if raw:
                relative = Path(os.fsdecode(raw))
                dest = run / 'untracked-sources' / relative
                dest.parent.mkdir(parents=True, exist_ok=True)
                shutil.copy2(ROOT / relative, dest)
        (run / 'commit.txt').write_bytes(subprocess.check_output(['git','rev-parse','HEAD'],cwd=ROOT))
        state['phase'] = 'Building all targets'
        report()
        build_dir = run / 'build'
        with (run / 'build.log').open('w') as output:
            subprocess.run(['cargo','+nightly','fuzz','build','-a','-O','--target-dir',str(build_dir)], cwd=ROOT, stdout=output, stderr=subprocess.STDOUT, check=True)
        state['phase'] = 'Running'
        report()
        def exercise(target):
            folder = run / target
            artifacts = folder / 'artifacts'
            artifacts.mkdir(parents=True)
            binary = build_dir / 'aarch64-apple-darwin/release' / target
            args = [str(binary), str(ROOT / 'fuzz/corpus' / target), f'-max_total_time={seconds[target]}', '-fork=3', '-rss_limit_mb=1536', '-timeout=10', '-max_len=262144', '-ignore_crashes=1', '-ignore_timeouts=1', '-ignore_ooms=1', f'-artifact_prefix={artifacts}/']
            (folder / 'command.json').write_text(json.dumps(args, indent=2))
            info = state['targets'][target]
            info.update(status='running', started=now(), epoch=time.time())
            report()
            try:
                with (folder / 'fuzzer.log').open('w') as output:
                    process = subprocess.Popen(args, cwd=folder, stdout=output, stderr=subprocess.STDOUT, start_new_session=True)
                    info['pid'] = process.pid
                    code = process.wait(timeout=seconds[target] + 300)
                info.update(status='completed' if code == 0 else f'failed (exit {code})', exit_code=code)
            except subprocess.TimeoutExpired:
                os.killpg(process.pid, signal.SIGKILL)
                process.wait()
                info['status'] = 'failed (campaign time limit)'
            except Exception as exc:
                info['status'] = f'failed ({exc})'
            info.update(elapsed=time.time()-info['epoch'], finished=now())
            report()
        with concurrent.futures.ThreadPoolExecutor(max_workers=3) as pool:
            futures = [pool.submit(exercise, target) for target in seconds]
            while not all(f.done() for f in futures):
                time.sleep(30)
                report()
            for future in futures:
                future.result()
        state['phase'] = 'Finished' if all(i['status']=='completed' for i in state['targets'].values()) else 'Finished with failures or incomplete targets'
        state['finished'] = now()
    except Exception as exc:
        state.update(phase='Failed', error=str(exc), finished=now())
        raise
    finally:
        report()

if __name__ == '__main__':
    main()
