#!/usr/bin/env python3
"""Exercise auto naming/collision safety and alternate CLI spelling with real exports."""
import argparse,hashlib,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser();p.add_argument('binary',type=lambda s:Path(s).resolve());a=p.parse_args()
with tempfile.TemporaryDirectory(prefix='rife-metal-rs-cli-') as temp:
 d=Path(temp);source=d/'clip.mp4'
 subprocess.run(['ffmpeg','-v','error','-f','lavfi','-i','testsrc2=size=320x180:rate=24','-frames:v','6','-c:v','libx264','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709',str(source)],check=True)
 original=hashlib.sha256(source.read_bytes()).hexdigest()
 for _ in range(2): subprocess.run([str(a.binary),str(source),'--tier','fast'],check=True,capture_output=True)
 first=d/'clip.60fps.mp4';second=d/'clip.60fps.2.mp4'
 assert first.is_file() and second.is_file()
 previous=first.read_bytes()
 failed=subprocess.run([str(a.binary),str(source),'-o',str(first)],capture_output=True)
 assert failed.returncode and first.read_bytes()==previous
 subprocess.run([str(a.binary),str(source),'-o',str(d/'alias.mov'),'--encoder','prores','--target-fps','60000/1001','--report',str(d/'alias.json')],check=True,capture_output=True)
 assert (d/'alias.json').is_file()
 assert original==hashlib.sha256(source.read_bytes()).hexdigest()
 assert not list(d.glob('.rife-metal-rs-*'))
print('PASS: automatic names, collision preservation, aliases, source integrity, staging cleanup')
