#!/usr/bin/env python3
"""Offline evaluation; creates only disposable databases. No provider calls."""
from pathlib import Path
import csv, datetime, hashlib, json, math, platform, subprocess, tempfile, time
ROOT = Path(__file__).resolve().parents[2]
BIN = ROOT / 'target/release/article_eval'
def command(args, **kw):
    return subprocess.run([str(a) for a in args], check=True, text=True, capture_output=True, **kw).stdout

def percent(values, p):
    return sorted(values)[max(0, math.ceil(len(values)*p)-1)]

def main():
    stamp = datetime.datetime.now(datetime.timezone.utc).strftime('%Y%m%dT%H%M%SZ')
    out = ROOT/'benchmarks/results'/f'article-{stamp}'
    out.mkdir(parents=True)
    meta = {'date_utc':stamp,'commit':command(['git','rev-parse','HEAD'],cwd=ROOT).strip(), 'hardware':command(['sysctl','-n','machdep.cpu.brand_string','hw.memsize']).strip(),'os':command(['sw_vers']).strip(),'rustc':command(['rustc','-Vv'],cwd=ROOT),'profile':'release','seeds':[41,42,43],'scale_warmups':8,'warm_samples_per_run':160,'context_samples_per_run':40,'reopened_samples_per_run':16,'definition':'reopened connection, warm OS cache; not physical cold disk','source_sha256':hashlib.sha256((ROOT/'benchmarks/brainbench/src/bin/article_eval.rs').read_bytes()).hexdigest()}
    (out/'environment.json').write_text(json.dumps(meta,indent=2))
    (out/'baseline.json').write_text(command([ROOT/'target/release/brainbench']))
    (out/'workspace-tests.log').write_text(Path('/tmp/brain-baseline-tests.log').read_text())
    for mode in ['lifecycle','quality']:
        (out/f'{mode}.json').write_text(command([BIN,mode]))
    scale_rows=[]
    for n in [100,1000,10000,50000,100000]:
        for seed in meta['seeds']:
            print(f'scale {n}, seed {seed}',flush=True)
            proc=subprocess.run(['/usr/bin/time','-l',str(BIN),'scale',str(n),str(seed)],capture_output=True,text=True,check=True)
            r=json.loads(proc.stdout);(out/f'scale-{n}-{seed}.json').write_text(proc.stdout);(out/f'scale-{n}-{seed}-resource.txt').write_text(proc.stderr)
            scale_rows.append({'count':n,'seed':seed,'database_mib':r['database_bytes_checkpointed']/2**20,'ingest_per_second':n*1000/r['ingestion_ms'],'insert_p95_ms':percent(r['insert_ms'],.95),'search_p50_ms':percent(r['warm_search_ms'],.5),'search_p95_ms':percent(r['warm_search_ms'],.95),'search_p99_ms':percent(r['warm_search_ms'],.99),'context_p95_ms':percent(r['context_ms'],.95),'reopened_p95_ms':percent(r['reopened_search_ms'],.95),'open_p95_ms':percent(r['open_ms'],.95),'violations':r['returned_scope_or_status_violations']})
    with (out/'scale.csv').open('w') as f:
        w=csv.DictWriter(f,fieldnames=scale_rows[0]);w.writeheader();w.writerows(scale_rows)
    concurrency=[]
    for readers,writers in [(1,1),(4,1),(4,4),(8,2)]:
        for repeat in range(3):
            with tempfile.TemporaryDirectory(prefix='brain-contention-') as temp:
                db=Path(temp)/'shared.db';gate=Path(temp)/'go';command([BIN,'init',db]);processes=[]
                for i in range(readers+writers):
                    role='read' if i<readers else 'write'
                    processes.append(subprocess.Popen([str(BIN),'worker',str(db),role,str(i),'400',str(gate)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True))
                deadline=time.monotonic()+30
                while len(list(Path(temp).glob('go.ready*')))<len(processes):
                    if time.monotonic()>deadline: raise RuntimeError('worker barrier timeout')
                    time.sleep(.01)
                start=time.monotonic();gate.touch();workers=[]
                for p in processes:
                    stdout,stderr=p.communicate(timeout=90)
                    if p.returncode: raise RuntimeError(stderr)
                    workers.append(json.loads(stdout))
                elapsed=time.monotonic()-start;check=json.loads(command([BIN,'check',db]));expected=1+sum(w['successes'] for w in workers if w['role']=='write')
                concurrency.append({'readers':readers,'writers':writers,'repeat':repeat,'elapsed_s':elapsed,'operations_per_second':sum(w['successes'] for w in workers)/elapsed,'workers':workers,'expected_records':expected,'persisted_records':check['status']['total_memories'],'doctor':check['doctor']})
                print(f'concurrency {readers}/{writers} repeat {repeat}',flush=True)
    (out/'concurrency.json').write_text(json.dumps(concurrency))
    # Deliberate 5s timeout while another independent process owns a write transaction.
    import sqlite3
    with tempfile.TemporaryDirectory(prefix='brain-busy-') as temp:
        db=Path(temp)/'busy.db';gate=Path(temp)/'go';command([BIN,'init',db])
        p=subprocess.Popen([str(BIN),'worker',str(db),'write','0','1',str(gate)],stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        while not gate.with_suffix('.ready0').exists(): time.sleep(.01)
        conn=sqlite3.connect(db);conn.execute('BEGIN IMMEDIATE');gate.touch();stdout,stderr=p.communicate(timeout=15);conn.rollback();conn.close()
        (out/'busy-timeout.json').write_text(stdout)
    (out/'process-checks.json').write_text(command(['python3', ROOT/'benchmarks/article-evaluation/process_checks.py']))
    command(['python3', ROOT/'benchmarks/article-evaluation/summarize.py', out])
    print(out,flush=True)
if __name__=='__main__': main()
