"""Write counts and upstream advisory references; count grouped aliases only once."""
from collections import defaultdict, Counter
import hashlib
import json
from pathlib import Path
import sys

folder = Path(sys.argv[1])
read = lambda name: json.loads((folder/name).read_text())
raw = read('raw.json')
rows = [entry for part in raw['results'] for entry in part['packages']]
inventory = read('inventory.json')
want = {p['purl'] for p in read('public.cdx.json')['components']}
scanned = {r['package']['purl'] for r in rows}
assert want and scanned == want and len(rows) == len(want)
totals = Counter(r['package']['ecosystem'] for r in rows)
found = []
for row in rows:
    if not row.get('vulnerabilities'):
        continue
    details = {v['id']: v for v in row['vulnerabilities']}
    group_notes = []
    for group in row['groups']:
        ids = group['ids']
        source = next((i for i in ids if i.startswith('GHSA-')),ids[0])
        record = details[source]
        name = row['package']['name']
        fixes = sorted({e['fixed'] for af in record.get('affected',[]) if af.get('package',{}).get('name','').lower()==name.lower()
                        for series in af.get('ranges',[]) for e in series.get('events',[]) if 'fixed' in e})
        group_notes.append({'id':source,'aliases':group['aliases'],'listed_fixes':fixes,
                            'max_severity':group.get('max_severity',''),'url':'https://osv.dev/vulnerability/'+source})
    found.append({'package':row['package'],'groups':len(group_notes),'advisories':group_notes})
result = {
    'scanned_at_utc':sys.argv[2] if len(sys.argv)>2 else '2026-12-26',
    'scanner':'OSV-Scanner 2.8.1, osv-scalibr 0.5.4, commit 1ee9155198d8701459969e99cf07c9520a7f2111',
    'public_package_versions':dict(totals),
    'affected_package_versions':len(found),
    'alias_deduplicated_advisory_groups':sum(row['groups'] for row in found),
    'compiler_external_cargo_dependencies':inventory['compiler_external_locked_dependencies'],
    'findings':found,
}
print(json.dumps(result,indent=2))
