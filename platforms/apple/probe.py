"""Probe fresh desktop sessions with temporary homes, no user documents."""
from concurrent.futures import ThreadPoolExecutor
from tempfile import TemporaryDirectory
from pathlib import Path
import os, re, subprocess, time, select
from build import APPS, TARGET

def probe(name):
    with TemporaryDirectory() as home:
        env = dict(HOME=home, PATH='/usr/bin:/bin', TMPDIR=home, SHELL='/bin/sh', BYO_CLIENT=name)
        with subprocess.Popen([TARGET/'debug'/APPS[name]], stdin=-1, stdout=-1, stderr=-1, cwd=home, env=env) as child:
            output = bytearray()
            try:
                child.stdin.write(b'\x1b_B+screen host:main main width=900 height=640 scale=1 device=desktop x=0 y=0\n\x1b\\')
                child.stdin.flush()
                end=time.monotonic()+2
                while time.monotonic()<end and len(output)<5000000:
                    if not select.select([child.stdout],[],[],0.1)[0]:continue
                    chunk=os.read(child.stdout.fileno(),65536)
                    if not chunk: break
                    output.extend(chunk)
            except BrokenPipeError:
                pass
            finally:
                child.terminate()
                try:child.wait(1)
                except subprocess.TimeoutExpired:child.kill()
            (TARGET/'apple'/f'{name}.apc').write_bytes(output)
            top = re.findall(rb'\+(app-window|window|layer|alert|popup) (\S+)',output)
            print(name,len(output),top[:2] or output[:90],flush=True)

if __name__=='__main__':
    with ThreadPoolExecutor(5) as pool:list(pool.map(probe,APPS))
