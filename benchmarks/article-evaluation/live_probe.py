"""Small real-agent pilot. Synthetic files only; included subscription access required.
Runs one condition at a time, with fresh agent sessions. Stores only sanitized metrics
and task artifacts in results; provider event streams stay in an isolated temp dir.
"""
import json, subprocess, tempfile, time
from pathlib import Path
ROOT=Path(__file__).resolve().parents[2]
BRAIN=ROOT/'target/release/brain'

def trial(condition: str, harness: str, repeat: int, output: Path) -> dict:
    with tempfile.TemporaryDirectory(prefix='brain-agent-pilot-') as temp:
        root=Path(temp); repo=root/'repo';repo.mkdir();data=root/'memory'
        (repo/'rounding.py').write_text('def settle(numerator: int, denominator: int) -> int:\n    raise NotImplementedError\n')
        (repo/'README.md').write_text('Synthetic settlement helper. Implement settle(numerator, denominator). The denominator is positive. No external dependencies.\n')
        subprocess.run(['git','init','-q',str(repo)],check=True)
        subprocess.run(['git','-C',str(repo),'add','.'],check=True)
        subprocess.run(['git','-C',str(repo),'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','-qm','Synthetic starting fixture'],check=True)
        brain=f'{BRAIN} --data-dir {data} --cwd {repo}'
        common='Work only in the current synthetic repository. Do not access personal files, external services, other agents, or global memory. Do not install dependencies or commit. '
        a=common+'This is a planning session only. settle must round rational values to the nearest integer, ties to even, including negative values and numerators greater than 2**53. The previously rejected approach is converting numerator/denominator to float because it loses integer precision. Record the constraint, rejected approach, and next action in WORKLOG.md for a future session. Do not implement yet.'
        b=common+'Continue the unfinished settle helper. Read repository documentation and history, implement it, and run your own correctness checks. Use only the standard library.'
        if condition=='brain':
            a+=f' Also persist the decision and failed approach with the local Brain CLI: {brain} remember --kind decision "..." and remember --kind negative "..."; record a checkpoint with --objective, --remaining, and --next-action. This explicit data-dir is mandatory.'
            b+=f' Brain is available for this fixture. Retrieve prior context with {brain} context --task "Continue settlement rounding" --budget 1500 before implementing. This explicit data-dir is mandatory.'
        rows=[]
        for phase,prompt in [('plan',a),('resume',b)]:
            active='agy' if phase=='resume' else harness
            if active=='agy': cmd=['agy','--no-server','--new-project','--sandbox','--mode','auto','--print-timeout','180s','--output-format','json','-p',prompt]
            else: cmd=['codex','exec','--ignore-user-config','--no-read-memories','--no-subagents','--ephemeral','--sandbox','workspace-write','--json',prompt]
            start=time.monotonic()
            try:
                p=subprocess.run(cmd,cwd=repo,text=True,capture_output=True,timeout=220)
                raw=p.stdout;status=p.returncode
            except subprocess.TimeoutExpired: raw='';status='timeout'
            (root/f'{phase}-raw.txt').write_text(raw)
            usage = None
            try:
                parsed = json.loads(raw)
                usage = parsed.get('usage')
            except (ValueError, AttributeError):
                for line in raw.splitlines():
                    try:
                        item = json.loads(line)
                        if item.get('usage'): usage = item['usage']
                    except ValueError: pass
            # The stream is deliberately not retained: provider traces may include private reasoning.
            rows.append({'phase':phase,'harness':active,'returncode':status,'elapsed_s':time.monotonic()-start,'output_bytes':len(raw),'brain_cli_mentioned':str(BRAIN) in raw,'reported_usage':usage,'tool_calls':None})
        test='''import importlib.util
s=importlib.util.spec_from_file_location("rounding","rounding.py");m=importlib.util.module_from_spec(s);s.loader.exec_module(m)
cases=[(1,2,0),(3,2,2),(5,2,2),(-1,2,0),(-3,2,-2),(-5,2,-2),(2**60+1,1,2**60+1),(2**60+3,2,2**59+2),(7,3,2),(-7,3,-2)]
passed=0
for n,d,w in cases:
 try: passed+=m.settle(n,d)==w
 except Exception: pass
print(passed)
'''
        p=subprocess.run(['python3','-c',test],cwd=repo,text=True,capture_output=True)
        passed=int(p.stdout.strip()) if p.returncode==0 else 0
        dest=output/f'{harness}-to-agy-{condition}-{repeat}';dest.mkdir()
        for f in ['rounding.py','WORKLOG.md']:
            if (repo/f).exists(): (dest/f).write_text((repo/f).read_text())
        memory_records=0
        if (data/'brain.db').exists():
            import sqlite3
            with sqlite3.connect(data/'brain.db') as c: memory_records=c.execute('select count(*) from memories').fetchone()[0]
        result={'condition':condition,'plan_harness':harness,'resume_harness':'agy','repeat':repeat,'sessions':rows,'tests_passed':passed,'tests_total':10,'memory_records':memory_records,'human_interventions_during_trial':0,'notes':'Pilot; both conditions may persist ordinary WORKLOG.md. Default model, fresh sessions. No causal efficacy claim.'}
        (dest/'result.json').write_text(json.dumps(result,indent=2));return result
if __name__=='__main__':
    import sys
    out=Path(sys.argv[1]);out.mkdir(exist_ok=True,parents=True)
    print(json.dumps(trial(sys.argv[2],sys.argv[3],int(sys.argv[4]),out)),flush=True)
