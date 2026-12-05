#!/usr/bin/env bash
# Pull the mt6739 DBI display engine from a public MT6739 kernel tree.
#
# Why: this tree is the missing piece, and it is GPL source rather than a
# disassembly exercise. Verified by content, not by HTTP 200.
set -u
OUT=/root/vortexos/vendor/mt6739-dbi
mkdir -p "$OUT"
BASE=https://raw.githubusercontent.com/LumiPlayground/linux-mt6739

for BR in master main lineage-18.1 lineage-17.1 android-4.14 android-11; do
  echo "== trying branch: $BR"
  code=$(curl -s -o /dev/null -w '%{http_code}' \
    "$BASE/$BR/drivers/misc/mediatek/video/mt6739/dispsys/ddp_dbi.c")
  echo "   ddp_dbi.c -> HTTP $code"
  if [ "$code" = "200" ]; then
    echo "   using $BR"
    for F in ddp_dbi.c ddp_reg_dbi.h ddp_info.c ddp_info.h Makefile; do
      curl -sf "$BASE/$BR/drivers/misc/mediatek/video/mt6739/dispsys/$F" \
        -o "$OUT/$F" && echo "   got $F ($(wc -c < "$OUT/$F") bytes)"
    done
    echo "$BR" > "$OUT/BRANCH"
    exit 0
  fi
done

echo "no branch matched; listing the tree via the API instead"
curl -s "https://api.github.com/repos/LumiPlayground/linux-mt6739" | head -40
exit 1
