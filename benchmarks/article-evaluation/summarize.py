"""Derive article numbers from a completed raw run, without changing observations."""
import csv,json,statistics,sys,re
from pathlib import Path
from run import percent
root=Path(sys.argv[1]);scales=list(csv.DictReader((root/'scale.csv').open()));summary={'scale':[],'concurrency':[],'quality':[]}
for n in [100,1000,10000,50000,100000]:
 rows=[r for r in scales if int(r['count'])==n]
 row={'count':n,'runs':len(rows)}
 for key in rows[0]:
  if key not in ['count','seed']:row[key]=statistics.median(float(r[key]) for r in rows)
 summary['scale'].append(row)
for config in [(1,1),(4,1),(4,4),(8,2)]:
 runs=[r for r in json.loads((root/'concurrency.json').read_text()) if (r['readers'],r['writers'])==config]
 row={'readers':config[0],'writers':config[1],'runs':len(runs),'operations_per_second':statistics.median(r['operations_per_second'] for r in runs),'errors':sum(len(w['errors']) for r in runs for w in r['workers']),'row_count_mismatches':sum(r['persisted_records']!=r['expected_records'] for r in runs)}
 for role in ['read','write']:
  vals=[v for r in runs for w in r['workers'] if w['role']==role for v in w['latency_ms']]
  row[role+'_p95_ms']=percent(vals,.95);row[role+'_samples']=len(vals)
 summary['concurrency'].append(row)
q=json.loads((root/'quality.json').read_text())
for mode in ['lexical','hash','hybrid','hybrid_links']:
 rows=[r for r in q['results'] if r['mode']==mode]
 summary['quality'].append({'mode':mode,'queries':q['queries'],**{k:statistics.mean(r[k] for r in rows) for k in ['recall_at_5','precision_at_5','reciprocal_rank','content_only_estimated_tokens']},'latency_p95_ms':percent([r['latency_ms'] for r in rows],.95)})
summary['lifecycle']=json.loads((root/'lifecycle.json').read_text());summary['baseline']=json.loads((root/'baseline.json').read_text());summary['environment']=json.loads((root/'environment.json').read_text());summary['busy_timeout']=json.loads((root/'busy-timeout.json').read_text())
summary['rss'] = []
for count in [100,1000,10000,50000,100000]:
 values = [int(re.search(r'(\d+)\s+maximum resident set size', f.read_text())[1])/2**20 for f in root.glob(f'scale-{count}-*-resource.txt')]
 summary['rss'].append({'count':count,'rss_mib_min':min(values),'rss_mib_max':max(values)})
(root/'summary.json').write_text(json.dumps(summary,indent=2))
print(json.dumps({k:summary[k] for k in ['scale','concurrency','quality','busy_timeout']},indent=2))
