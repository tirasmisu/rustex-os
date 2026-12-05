#!/usr/bin/env bash
set -u
BR=mt6739-staging
API=https://api.github.com/repos/LumiPlayground/linux-mt6739/contents
echo "== top level of $BR =="
curl -s "$API?ref=$BR" | python3 -c '
import json,sys
d=json.load(sys.stdin)
if isinstance(d, dict): print(" ", d.get("message")); raise SystemExit
print("  ", " ".join(sorted(f["name"] for f in d)))
'
echo
echo "== does drivers/misc/mediatek exist? =="
curl -s "$API/drivers/misc?ref=$BR" | python3 -c '
import json,sys
d=json.load(sys.stdin)
if isinstance(d, dict): print("  ", d.get("message")); raise SystemExit
names=sorted(f["name"] for f in d)
print("  ", " ".join(names))
print("   -> mediatek present:", any(n=="mediatek" for n in names))
'
