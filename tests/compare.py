#!/usr/bin/env python3
"""Sequential end-to-end comparison with rife-video --backend metal. No frame files."""
import argparse,json,re,statistics,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
p.add_argument('input',type=Path)
p.add_argument('directory',type=Path,help='new output directory')
p.add_argument('--binary',default='rife-metal-rs')
p.add_argument('--reference',default='rife-video')
p.add_argument('--repeats',type=int,default=3)
a=p.parse_args();a.directory.mkdir(parents=True,exist_ok=False)
rows=[]
for repeat in range(a.repeats):
 for name,binary,extra in [('rust',a.binary,[]),('reference',a.reference,['--backend','metal'])]:
  prefix=a.directory/f'{name}-{repeat}'
  with prefix.with_suffix('.log').open('w') as log:
   subprocess.run([binary,str(a.input),str(prefix.with_suffix('.mp4')),'--tier','hq','--codec','hevc','--stats',str(prefix.with_suffix('.json')),*extra],stdout=log,stderr=log,check=True)
  data=json.loads(prefix.with_suffix('.json').read_text());rows.append(dict(engine=name,stats=data))
  print(name,repeat,round(data['wall_s'],3),round(data['output_fps_end_to_end'],2),flush=True)
quality=subprocess.run(['ffmpeg','-v','info','-i',str(a.directory/'rust-0.mp4'),'-i',str(a.directory/'reference-0.mp4'),'-lavfi','psnr','-f','null','-'],capture_output=True,text=True,check=True)
line=next(l for l in quality.stderr.splitlines() if 'PSNR y:' in l)
print(line)
summary={name:dict(median_wall_s=statistics.median(r['stats']['wall_s'] for r in rows if r['engine']==name),median_output_fps=statistics.median(r['stats']['output_fps_end_to_end'] for r in rows if r['engine']==name)) for name in ['rust','reference']}
(a.directory/'comparison.json').write_text(json.dumps(dict(summary=summary,psnr=line,runs=rows),indent=2))
assert 'average:inf' in line, 'decoded output differs; inspect report before claiming parity'
