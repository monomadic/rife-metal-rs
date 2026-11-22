#!/usr/bin/env python3
"""Paired sustained Abner-plugin runtime trials; uses the same compiled driver."""
import argparse,json,os,re,subprocess,hashlib
from pathlib import Path
p=argparse.ArgumentParser();p.add_argument('input',type=Path);p.add_argument('--driver',type=Path,required=True);p.add_argument('--reference',type=Path,required=True);p.add_argument('--candidate',type=Path,required=True);p.add_argument('--directory',type=Path,required=True);p.add_argument('--seconds',type=int,default=60);p.add_argument('--runtimes',nargs='+',choices=['swift','rust'],default=['swift','rust'],help='Selected runtimes; Rust always includes a fresh Swift baseline');a=p.parse_args();a.directory.mkdir(parents=True,exist_ok=True)
# A separated historical baseline can drift with thermals/background work.
if 'rust' in a.runtimes and 'swift' not in a.runtimes:a.runtimes.insert(0,'swift')
assert a.seconds>=60,'sustained trials require at least 60 seconds'
meta={'source':str(a.input.resolve()),'source_sha256':hashlib.sha256(a.input.read_bytes()).hexdigest(),'driver':str(a.driver.resolve()),'driver_sha256':hashlib.sha256(a.driver.read_bytes()).hexdigest(),'seconds_per_trial':a.seconds,'warmup_source_frames':3,'input_fps':30,'output_fps':60,'encoding':False,'scaling':'looped source bicubic-scaled to 1920x1080 and 3840x2160','machine':subprocess.check_output(['sysctl','-n','machdep.cpu.brand_string'],text=True).strip(),'libraries':{name:{'path':str(path.resolve()),'sha256':hashlib.sha256(path.read_bytes()).hexdigest()} for name,path in [('swift',a.reference),('rust',a.candidate)]}}
(a.directory/'metadata.json').write_text(json.dumps(meta,indent=2)+'\n')
with (a.directory/'paired.jsonl').open('w',buffering=1) as out:
 for width in [1920,3840]:
  for tier in ['hq','balanced','fast']:
   for name,lib in [('swift',a.reference),('rust',a.candidate)]:
    if name not in a.runtimes:continue
    env=dict(os.environ,RIFE_BENCH_CASE=f'{width}:{tier}',RIFE_METAL_LIBRARY=str(lib.resolve()));env.pop('RIFE_METAL_RESOURCES',None)
    print(f'Starting {width} {tier} {name}',flush=True)
    r=subprocess.run(['/usr/bin/time','-l',str(a.driver.resolve()),str(a.input.resolve()),str(a.seconds)],env=env,text=True,capture_output=True,check=True)
    row=json.loads(r.stdout);row['runtime']=name
    rss=re.search(r'(\d+)\s+maximum resident set size',r.stderr);row['maximum_rss_bytes']=int(rss.group(1)) if rss else None
    out.write(json.dumps(row)+'\n');print(json.dumps(row),flush=True)
print('Benchmark complete',flush=True)
