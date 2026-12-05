package com.vortex.shell;

import android.Manifest;
import android.app.Activity;
import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;
import android.content.IntentFilter;
import android.content.pm.PackageManager;
import android.os.BatteryManager;
import android.os.Bundle;
import android.view.KeyEvent;

import java.util.ArrayList;
import java.util.List;

/**
 * Stage 1 shell.
 *
 * One Activity, one custom view, no libraries. The whole UI is drawn with
 * Canvas so that "make it look nice" later is a matter of changing paint
 * values here rather than swapping frameworks.
 *
 * Input model is the hard constraint: 240x320, no touchscreen, 12-key keypad
 * plus a D-pad. Every screen must be reachable without touching the screen.
 */
public class MainActivity extends Activity {

    private static final int REQ_PERMS = 41;
    private static final String[] NEEDED = {
            Manifest.permission.READ_CONTACTS,
            Manifest.permission.READ_SMS,
            Manifest.permission.SEND_SMS,
            Manifest.permission.READ_CALL_LOG,
    };

    private ShellView view;
    private int batteryPct = -1;
    private boolean charging = false;

    private final BroadcastReceiver batteryReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            int level = intent.getIntExtra(BatteryManager.EXTRA_LEVEL, -1);
            int scale = intent.getIntExtra(BatteryManager.EXTRA_SCALE, 100);
            int status = intent.getIntExtra(BatteryManager.EXTRA_STATUS, -1);
            if (level >= 0 && scale > 0) {
                batteryPct = (level * 100) / scale;
            }
            charging = status == BatteryManager.BATTERY_STATUS_CHARGING
                    || status == BatteryManager.BATTERY_STATUS_FULL;
            if (view != null) {
                view.setBattery(batteryPct, charging);
            }
        }
    };

    // ACTION_USER_UNLOCKED is only delivered to registered receivers.
    private final BroadcastReceiver unlockReceiver = new BroadcastReceiver() {
        @Override
        public void onReceive(Context context, Intent intent) {
            if (view != null) {
                view.reloadData();
            }
        }
    };

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);

        // Deliberately NOT setting FLAG_KEEP_SCREEN_ON: this is a 1000 mAh phone
        // in a flip body. Holding the screen on forever would drain it in a
        // pocket once the lid is shut. The normal screen timeout applies, and
        // the power key still sleeps the device, so behaviour matches the stock
        // launcher instead of fighting it.

        view = new ShellView(this);
        setContentView(view);

        // Battery is push-based, so there is no polling and no wakeups.
        Intent sticky = registerReceiver(batteryReceiver,
                new IntentFilter(Intent.ACTION_BATTERY_CHANGED));
        if (sticky != null) {
            batteryReceiver.onReceive(this, sticky);
        }
        registerReceiver(unlockReceiver, new IntentFilter(Intent.ACTION_USER_UNLOCKED));

        requestNeededPermissions();
    }

    /**
     * Ask for contacts/SMS access once.
     *
     * The permission dialog is a normal focusable dialog, so the D-pad works on
     * it even though the phone has no touchscreen. Everything in the shell
     * degrades gracefully if these are refused, so a refusal is not fatal.
     */
    private void requestNeededPermissions() {
        List<String> missing = new ArrayList<>();
        for (String p : NEEDED) {
            if (checkSelfPermission(p) != PackageManager.PERMISSION_GRANTED) {
                missing.add(p);
            }
        }
        if (!missing.isEmpty()) {
            requestPermissions(missing.toArray(new String[0]), REQ_PERMS);
        }
    }

    @Override
    public void onRequestPermissionsResult(int requestCode, String[] permissions,
                                           int[] grantResults) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults);
        if (requestCode == REQ_PERMS && view != null) {
            view.reloadData();
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        if (view != null) {
            view.onShown();
        }
    }

    @Override
    protected void onDestroy() {
        try {
            unregisterReceiver(batteryReceiver);
            unregisterReceiver(unlockReceiver);
        } catch (IllegalArgumentException ignored) {
            // receiver was never registered; nothing to undo
        }
        super.onDestroy();
    }

    /**
     * All key handling lives here so the view stays a pure renderer.
     *
     * Return false only for keys we genuinely do not consume, so that system
     * behaviour (volume, power) still works.
     */
    @Override
    public boolean onKeyDown(int keyCode, KeyEvent event) {
        switch (keyCode) {
            // Volume must pass through to the system.
            case KeyEvent.KEYCODE_VOLUME_UP:
            case KeyEvent.KEYCODE_VOLUME_DOWN:
                return super.onKeyDown(keyCode, event);

            // The hinge is a HALL sensor that emits the ALT pair, not the key
            // matrix. Close arrives as ALT_LEFT, open as ALT_RIGHT.
            case KeyEvent.KEYCODE_ALT_LEFT:
                if (event.getRepeatCount() == 0) {
                    view.setLidClosed(true);
                    return true;
                }
                return false;
            case KeyEvent.KEYCODE_ALT_RIGHT:
                if (event.getRepeatCount() == 0) {
                    view.setLidClosed(false);
                    return true;
                }
                return false;

            // Power: let the system handle long-press to power off.
            case KeyEvent.KEYCODE_POWER:
                return super.onKeyDown(keyCode, event);
        }

        return view.handleKey(keyCode) || super.onKeyDown(keyCode, event);
    }
}
