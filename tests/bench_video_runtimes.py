#!/usr/bin/env python3
"""Matched full-CLI hardware HEVC trials on looped, scaled real-video fixtures."""
import argparse,json,subprocess,tempfile,time,hashlib
from pathlib import Path
p=argparse.ArgumentParser();p.add_argument('input',type=Path);p.add_argument('--reference',type=Path,required=True);p.add_argument('--candidate',type=Path,required=True);p.add_argument('--directory',type=Path,required=True);p.add_argument('--fixtures',type=Path,required=True);p.add_argument('--prepare-only',action='store_true');a=p.parse_args();a.directory.mkdir(parents=True,exist_ok=True);a.fixtures.mkdir(parents=True,exist_ok=True)
cases=[(1920,1080,'balanced',120),(3840,2160,'fast',60)]
def run(cmd):
 r=subprocess.run([str(x) for x in cmd],capture_output=True,text=True,timeout=900)
 if r.returncode:raise RuntimeError(f'{cmd}\n{r.stderr}')
 return r
for w,h,tier,seconds in cases:
 fixture=a.fixtures/f'{w}x{h}-{seconds}s.mp4'
 if not fixture.exists():
  print(f'Preparing {fixture.name}',flush=True)
  run(['ffmpeg','-v','error','-stream_loop','-1','-i',a.input.resolve(),'-an','-vf',f'scale={w}:{h}:flags=bicubic','-t',seconds,'-c:v','hevc_videotoolbox','-allow_sw','0','-b:v','8M','-tag:v','hvc1','-color_primaries','bt709','-color_trc','bt709','-colorspace','bt709',fixture])
if a.prepare_only:raise SystemExit(0)
with (a.directory/'video-paired.jsonl').open('w',buffering=1) as output:
 for w,h,tier,seconds in cases:
  fixture=a.fixtures/f'{w}x{h}-{seconds}s.mp4'
  for name,binary in [('swift',a.reference),('rust',a.candidate)]:
   with tempfile.TemporaryDirectory(prefix='rife-port-video-bench-') as temp:
    d=Path(temp);print(f'Starting {w} {tier} {name}',flush=True)
    run([binary.resolve(),fixture,'-o',d/'out.mp4','--fps','60','--tier',tier,'--codec','hevc','--audio','none','--stats',d/'stats.json'])
    row=json.loads((d/'stats.json').read_text());row['version']=name;row['fixture_sha256']=hashlib.sha256(fixture.read_bytes()).hexdigest()
    assert row['wall_s']>=60,'trial too short; lengthen fixture and repeat both runtimes'
    assert row['hardware_decode_verified'] and row['hardware_encode_required'];assert row['output_frames']==seconds*60
    output.write(json.dumps(row)+'\n');print(f'{w} {tier} {name}: {row["wall_s"]:.2f}s, {row["output_fps_end_to_end"]:.2f} fps',flush=True)
print('Video benchmark complete',flush=True)
