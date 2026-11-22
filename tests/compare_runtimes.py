#!/usr/bin/env python3
"""Full-video Swift/Rust export parity. No PNG or raw-frame files are written."""
import argparse,hashlib,json,os,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser();p.add_argument('input',type=Path);p.add_argument('--reference',type=Path,required=True);p.add_argument('--candidate',type=Path,required=True);p.add_argument('--report',type=Path,required=True);a=p.parse_args()
def run(args):
 r=subprocess.run([str(x) for x in args],capture_output=True,text=True,timeout=300)
 if r.returncode:raise RuntimeError(f'{args}\n{r.stderr}')
 return r.stdout
def hashes(path):
 text=run(['ffmpeg','-v','error','-i',path,'-map','0:v:0','-f','framemd5','-'])
 return [s.split(',')[-1].strip() for s in text.splitlines() if s and not s.startswith('#')]
rows=[]
for codec,extension in [('hevc','mp4'),('prores','mov'),('av1','mkv')]:
 for tier in ['hq','balanced','fast']:
  with tempfile.TemporaryDirectory(prefix='rife-port-compare-') as temp:
   d=Path(temp);stats=[];videos=[]
   for name,binary in [('swift',a.reference),('rust',a.candidate)]:
    out=d/f'{name}.{extension}';stat=d/f'{name}.json'
    run([binary.resolve(),a.input.resolve(),'-o',out,'--codec',codec,'--tier',tier,'--stats',stat]);stats.append(json.loads(stat.read_text()));videos.append(out)
   for key in ['input_frames','output_frames','generated_frames','copied_frames','tail_frames','duration_s','hardware_decode_verified','hardware_encode_required']:
    assert stats[0][key]==stats[1][key],(codec,tier,key,stats)
   before,after=map(hashes,videos);assert before==after,(codec,tier,'decoded frame pixels differ')
   assert len(before)==stats[1]['output_frames']
   assert stats[1]['runtime']=='rust-metal-bridge'
   row={'codec':codec,'tier':tier,'frames':len(before),'decoded_frames_exact':True,'reference_wall_s':stats[0]['wall_s'],'rust_wall_s':stats[1]['wall_s'],'reference':stats[0],'rust':stats[1]}
   rows.append(row);a.report.write_text(json.dumps({'source':str(a.input.resolve()),'source_sha256':hashlib.sha256(a.input.read_bytes()).hexdigest(),'results':rows},indent=2)+'\n');print(f'{codec} {tier}: {len(before)} decoded frames identical',flush=True)
