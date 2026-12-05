#!/system/bin/sh
# One-line boot health snapshot. Pushed to /data/local/tmp and run by
# tools\boot-watch.ps1 so no shell quoting has to survive PowerShell.
up=$(cut -d' ' -f1 /proc/uptime)
k=$(uname -v | cut -d' ' -f1)
gpu=$(awk '/pvrsrvkm/{print $2+$3+$4+$5}' /proc/interrupts)
dbi=$(awk '/dbi0/{print $2+$3+$4+$5}' /proc/interrupts)
pmic=$(awk '/mt6358-pmic/{print $2+$3+$4+$5}' /proc/interrupts)
wdt=$(dmesg 2>/dev/null | grep -c 'CHRWDT IRQ')
load=$(cut -d' ' -f1-3 /proc/loadavg)
echo "up=$up k=$k anim=$(getprop init.svc.bootanim) done=$(getprop sys.boot_completed) gpu_irq=$gpu dbi_irq=$dbi pmic_irq=$pmic chrwdt_log=$wdt load=$load"
