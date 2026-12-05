#!/system/bin/sh
# Backlight pin (GPIO85) across screen off/on, and backlight errors in dmesg.
M=/sys/bus/platform/devices/1000b000.pinctrl/mt_gpio
B=/sys/class/leds/lcd-backlight/brightness
st() { echo "$1: gpio$(grep '^085' $M) brightness=$(cat $B)"; }
st awake
input keyevent KEYCODE_SLEEP; sleep 4
st asleep
input keyevent KEYCODE_WAKEUP; sleep 4
st woken
echo "--- backlight lines in dmesg ---"
dmesg | grep -i -E 'set_backlight|backlight level|lcm_backlight|pctrl|lookup state' | tail -10
