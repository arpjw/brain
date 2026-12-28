"""Independent MCP process handoff, optimistic revision race, and real Git scopes."""
from pathlib import Path
import concurrent.futures, json, subprocess, tempfile
ROOT=Path(__file__).resolve().parents[2]; BIN=ROOT/'target/release/brain'
class MCP:
    def __init__(self,data,repo,harness):
        self.p=subprocess.Popen([str(BIN),'--data-dir',str(data),'--cwd',str(repo),'mcp','--harness',harness],stdin=subprocess.PIPE,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True)
        self.rpc('initialize',{})
    def rpc(self,method,params):
        self.p.stdin.write(json.dumps({'jsonrpc':'2.0','id':1,'method':method,'params':params})+'\n');self.p.stdin.flush()
        return json.loads(self.p.stdout.readline())
    def call(self,name,**args):
        r=self.rpc('tools/call',{'name':name,'arguments':args})['result']
        if r.get('isError'):return {'error':r['content'][0]['text']}
        return json.loads(r['content'][0]['text'])
    def close(self,kill=False):
        if kill:self.p.kill()
        else:self.p.stdin.close()
        self.p.wait(timeout=10)
def git(repo,*args):return subprocess.run(['git','-C',str(repo),*args],check=True,capture_output=True,text=True).stdout

def run():
    results=[]
    for abrupt in [False,True]:
      with tempfile.TemporaryDirectory(prefix='brain-mcp-eval-') as temp:
        root=Path(temp);repo=root/'repo';repo.mkdir();data=root/'data'
        git(repo,'init','-b','main');git(repo,'-c','user.name=Fixture','-c','user.email=fixture@example.invalid','commit','--allow-empty','-m','fixture')
        a=MCP(data,repo,'codex')
        constraint=a.call('brain_remember',kind='semantic',content='Pricing settlement requires half-to-even rounding.',importance='high')
        decision=a.call('brain_remember',kind='decision',content='Pricing representation: fixed-point i64 basis points.',importance='high')
        a.call('brain_remember',kind='negative',content='Pricing rejected rust_decimal in the synthetic hot-loop fixture.',importance='high')
        a.call('brain_checkpoint',objective='Pricing migration',remaining=['Implement half_to_even_div_bps'],next_action='Implement half_to_even_div_bps')
        scope=decision['memory']['scope']
        event={'kind':'test.executed','source':{'harness':'synthetic-test'},'session_id':None,'scope':scope,'idempotency_key':'synthetic-benchmark','timestamp':None,'payload':{'benchmark':'pricing_inner_loop','i64_bps_p99_ns':410,'rust_decimal_p99_ns':1560,'synthetic':True}}
        p=subprocess.run([str(BIN),'--data-dir',str(data),'--cwd',str(repo),'ingest'],input=json.dumps(event),text=True,capture_output=True)
        if p.returncode:raise RuntimeError(p.stderr)
        a.close(abrupt)
        b=MCP(data,repo,'antigravity');ctx=b.call('brain_context',task='Continue pricing migration',budget=2000)['rendered_text']
        evidence=b.call('brain_log_query',sql="SELECT json_extract(payload_json, '$.rust_decimal_p99_ns') FROM events WHERE kind='test.executed'",max_rows=5)
        checks={word:word in ctx for word in ['half-to-even','i64','rust_decimal','half_to_even_div_bps']}
        # Two independent processes race with the same expected revision. Exactly one can win.
        c=MCP(data,repo,'codex');mid=decision['memory']['id']
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            futures=[pool.submit(client.call,'brain_revise',memory_id=mid,expected_revision=1,content=f'Pricing revised by process {i}') for i,client in enumerate([b,c])]
            race=[f.result() for f in futures]
        wins=sum('error' not in r for r in race)
        b.call('brain_remember',kind='decision',scope='repository',content='shared repository decision needle')
        c.close();b.close()
        wt=root/'worktree';git(repo,'worktree','add','-b','experiment',str(wt))
        w=MCP(data,wt,'worktree');hits=w.call('brain_recall',query='pricing shared needle',limit=100)
        contents=[h['memory']['content'] for h in hits['hits']]
        w.close()
        results.append({'abrupt_termination':abrupt,'context_checks':checks,'evidence_recovered':evidence['rows'][0][0]==1560,'optimistic_revision_winners':wins,'optimistic_revision_rejections':2-wins,'cross_worktree_repo_memory_visible':any('shared repository' in x for x in contents),'sibling_branch_memory_leaks':sum('Pricing' in x for x in contents)})
    return results
if __name__=='__main__':print(json.dumps(run(),indent=2))
