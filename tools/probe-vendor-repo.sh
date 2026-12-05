#!/usr/bin/env bash
set -u
REPO=droidian-mt6833/kernel-xiaomi-mt6833
SHA=6bb2502608233b6bc7c158f0f37653f7a955ced0
echo "== files in commit $SHA =="
curl -s "https://api.github.com/repos/$REPO/commits/$SHA" | python3 -c '
import json,sys
d=json.load(sys.stdin)
if "files" not in d:
    print("  message:", d.get("message")); raise SystemExit
for f in d["files"]:
    print("  ", f["status"], f["filename"])
'
echo
echo "== can we fetch ddp_dbi.c at that SHA? =="
for p in drivers/misc/mediatek/video/mt6739/dispsys/ddp_dbi.c \
         drivers/misc/mediatek/video/mt6739/dispsys/ddp_reg_dbi.h ; do
  code=$(curl -s -o /dev/null -w '%{http_code}' \
    "https://raw.githubusercontent.com/$REPO/$SHA/$p")
  echo "  [$code] $p"
done
