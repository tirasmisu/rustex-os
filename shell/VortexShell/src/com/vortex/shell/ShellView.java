package com.vortex.shell;

import android.content.Context;
import android.content.Intent;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.os.Handler;
import android.os.Looper;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;

import java.text.SimpleDateFormat;
import java.util.Date;
import java.util.Locale;

/**
 * The entire Stage 1 UI, drawn by hand.
 *
 * Design constraints, all measured from the device:
 *   240 x 320 pixels, no touchscreen, 12-key keypad + D-pad.
 *   Only these keys exist: 0-9, *, #, D-pad + center, soft-right, menu, back,
 *   call, hangup, volume, power. There is no KEY_CAMERA and no KEY_STAR,
 *   despite what mtk-kpd.kl claims.
 *
 * Layout is expressed in a 240x320 design space and scaled, so the same code
 * will still look right if a second panel size appears later.
 */
public class ShellView extends View {

    private static final String TAG = "VortexShell";

    private static final int DESIGN_W = 240;
    private static final int DESIGN_H = 320;

    // Palette. Deliberately plain for now; this is the one place to change when
    // the shell should start looking good.
    private static final int COL_BG = 0xFF000000;
    private static final int COL_FG = 0xFFEDEDED;
    private static final int COL_DIM = 0xFF8A8A8A;
    private static final int COL_ACCENT = 0xFF4F9CF9;
    private static final int COL_LINE = 0xFF2A2A2A;

    private enum Screen {
        HOME, DIALER, MESSAGES, CONTACTS, CAMERA, SETTINGS, ABOUT
    }

    private static final String[] MENU = {
            "Dialer", "Messages", "Contacts", "Camera", "Settings", "About"
    };
    private static final Screen[] MENU_TARGET = {
            Screen.DIALER, Screen.MESSAGES, Screen.CONTACTS,
            Screen.CAMERA, Screen.SETTINGS, Screen.ABOUT
    };

    private Screen screen = Screen.HOME;
    private int selected = 0;
    private int batteryPct = -1;
    private boolean charging = false;
    private boolean lidClosed = false;
    private String dialed = "";

    private float scale = 1f;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint text = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final SimpleDateFormat clockFormat =
            new SimpleDateFormat("HH:mm", Locale.US);

    /**
     * The header shows a clock, but nothing redraws the view on its own, so the
     * time would freeze at whatever it showed when the screen was first drawn
     * (BufferQueue reported ~0.06 fps, i.e. it was genuinely static).
     *
     * This posts a single invalidate aligned to the next minute boundary rather
     * than ticking every second: one redraw per minute is enough for a clock and
     * costs almost nothing on a 1000 mAh battery.
     */
    private final Handler handler = new Handler(Looper.getMainLooper());
    private final Runnable minuteTick = new Runnable() {
        @Override
        public void run() {
            invalidate();
            scheduleMinuteTick();
        }
    };

    private void scheduleMinuteTick() {
        handler.removeCallbacks(minuteTick);
        long now = System.currentTimeMillis();
        // ms until the next wall-clock minute, plus a small margin so the
        // displayed minute has definitely changed, not landed on the boundary.
        long delay = 60000L - (now % 60000L) + 250L;
        handler.postDelayed(minuteTick, delay);
    }

    public ShellView(Context context) {
        super(context);
        setFocusable(true);
        setFocusableInTouchMode(true);
        setBackgroundColor(COL_BG);
        text.setTypeface(Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL));
        paint.setStyle(Paint.Style.FILL);
    }

    // ---- state from the Activity -------------------------------------------

    public void setBattery(int pct, boolean isCharging) {
        batteryPct = pct;
        charging = isCharging;
        invalidate();
    }

    public void setLidClosed(boolean closed) {
        Log.d(TAG, "lid " + (closed ? "CLOSED" : "OPEN"));
        if (lidClosed != closed) {
            lidClosed = closed;
            if (closed) {
                // A closed flip cannot be navigated, so home out.
                screen = Screen.HOME;
            }
            invalidate();
        }
    }

    public void onShown() {
        requestFocus();
        scheduleMinuteTick();
        invalidate();
    }

    /**
     * Stop ticking when detached. Without this the handler keeps a reference to
     * the view and redraws offscreen.
     */
    @Override
    protected void onDetachedFromWindow() {
        handler.removeCallbacks(minuteTick);
        super.onDetachedFromWindow();
    }

    // ---- input -------------------------------------------------------------

    /**
     * @return true if the key was consumed by the shell.
     */
    public boolean handleKey(int keyCode) {
        if (lidClosed) {
            // Self-healing open. Relying on ALT_RIGHT alone is unsafe: measured
            // on device, ALT_LEFT closes reliably but the open event can be
            // swallowed, which left the UI stuck on the clock screen with no
            // way back. Since a key can only be pressed by someone looking at
            // the screen, any key is proof the lid is open.
            lidClosed = false;
            screen = Screen.HOME;
            invalidate();
            return true;
        }

        switch (keyCode) {
            case KeyEvent.KEYCODE_DPAD_UP:
                move(-1);
                return true;
            case KeyEvent.KEYCODE_DPAD_DOWN:
                move(1);
                return true;
            case KeyEvent.KEYCODE_DPAD_LEFT:
            case KeyEvent.KEYCODE_DPAD_RIGHT:
                // Reserved for horizontal navigation; nothing needs it yet.
                return true;
            case KeyEvent.KEYCODE_DPAD_CENTER:
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER:
                activate();
                return true;
            case KeyEvent.KEYCODE_BACK:
                if (screen == Screen.HOME) {
                    return false;   // let the system handle it at the root
                }
                if (screen == Screen.DIALER && !dialed.isEmpty()) {
                    dialed = "";
                    invalidate();
                    return true;
                }
                goHome();
                return true;
            case KeyEvent.KEYCODE_MENU:
            case KeyEvent.KEYCODE_SOFT_RIGHT:
                goHome();
                return true;
            case KeyEvent.KEYCODE_CALL:
                return onCallKey();
            case KeyEvent.KEYCODE_ENDCALL:
                if (screen == Screen.HOME) {
                    return false;
                }
                goHome();
                return true;
        }

        char digit = digitFor(keyCode);
        if (digit != 0) {
            return onDigit(digit);
        }
        return false;
    }

    private static char digitFor(int keyCode) {
        if (keyCode >= KeyEvent.KEYCODE_0 && keyCode <= KeyEvent.KEYCODE_9) {
            return (char) ('0' + (keyCode - KeyEvent.KEYCODE_0));
        }
        if (keyCode == KeyEvent.KEYCODE_STAR) {
            return '*';
        }
        if (keyCode == KeyEvent.KEYCODE_POUND) {
            return '#';
        }
        return 0;
    }

    private boolean onDigit(char d) {
        if (screen == Screen.DIALER) {
            if (dialed.length() < 20) {
                dialed += d;
                invalidate();
            }
            return true;
        }
        if (screen == Screen.HOME && d >= '1' && d <= '6') {
            selected = d - '1';
            activate();
            return true;
        }
        return false;
    }

    private boolean onCallKey() {
        if (screen != Screen.DIALER || dialed.isEmpty()) {
            // No call history yet, so nothing to redial.
            return true;
        }
        // Stage 1 bridge: hand the number to the platform dialer so the phone
        // stays usable. Placing calls from our own UI needs the Telecom path
        // and is a Stage 2/4 job.
        try {
            Intent intent = new Intent(Intent.ACTION_DIAL);
            intent.setData(android.net.Uri.parse("tel:" + dialed));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            getContext().startActivity(intent);
        } catch (Exception ignored) {
            // No dialer installed; stay put rather than crashing.
        }
        return true;
    }

    private void move(int delta) {
        if (screen != Screen.HOME) {
            return;
        }
        selected = (selected + delta + MENU.length) % MENU.length;
        invalidate();
    }

    private void activate() {
        if (screen == Screen.HOME) {
            screen = MENU_TARGET[selected];
            invalidate();
        }
    }

    private void goHome() {
        screen = Screen.HOME;
        invalidate();
    }

    // ---- drawing -----------------------------------------------------------

    @Override
    protected void onSizeChanged(int w, int h, int oldw, int oldh) {
        super.onSizeChanged(w, h, oldw, oldh);
        scale = Math.min(w / (float) DESIGN_W, h / (float) DESIGN_H);
    }

    @Override
    protected void onDraw(Canvas canvas) {
        super.onDraw(canvas);
        canvas.drawColor(COL_BG);

        if (lidClosed) {
            drawClosed(canvas);
            return;
        }

        float w = getWidth();
        float headerH = 24 * scale;
        float footerH = 34 * scale;

        drawHeader(canvas, w, headerH);

        float listTop = headerH;
        float listBottom = getHeight() - footerH;

        switch (screen) {
            case HOME:
                drawMenu(canvas, w, listTop, listBottom);
                break;
            case DIALER:
                drawDialer(canvas, w, listTop, listBottom);
                break;
            case ABOUT:
                drawAbout(canvas, w, listTop, listBottom);
                break;
            default:
                drawPlaceholder(canvas, w, listTop, listBottom);
                break;
        }

        drawFooter(canvas, w, listBottom);
    }

    private void drawHeader(Canvas canvas, float w, float h) {
        paint.setColor(COL_LINE);
        canvas.drawRect(0, h - 1, w, h, paint);

        text.setColor(COL_FG);
        text.setTextSize(11 * scale);
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.BOLD));
        canvas.drawText(title(), 8 * scale, h - 8 * scale, text);

        // Right side: battery then clock. Battery is omitted until known,
        // rather than showing a made-up value.
        String right = clockFormat.format(new Date());
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        float clockW = text.measureText(right);
        canvas.drawText(right, w - 8 * scale - clockW, h - 8 * scale, text);

        if (batteryPct >= 0) {
            String b = batteryPct + (charging ? "+" : "") + "%";
            text.setTextSize(9 * scale);
            float bw = text.measureText(b);
            text.setColor(charging ? COL_ACCENT : COL_DIM);
            canvas.drawText(b, w - 8 * scale - clockW - 6 * scale - bw,
                    h - 8 * scale, text);
        }
    }

    private String title() {
        switch (screen) {
            case HOME: return "SHELL";
            case DIALER: return "DIALER";
            case MESSAGES: return "MESSAGES";
            case CONTACTS: return "CONTACTS";
            case CAMERA: return "CAMERA";
            case SETTINGS: return "SETTINGS";
            case ABOUT: return "ABOUT";
            default: return "SHELL";
        }
    }

    private void drawMenu(Canvas canvas, float w, float top, float bottom) {
        float rowH = (bottom - top) / MENU.length;
        text.setTextSize(15 * scale);
        text.setTypeface(Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL));

        for (int i = 0; i < MENU.length; i++) {
            float y = top + i * rowH;
            boolean sel = i == selected;

            if (sel) {
                rect.set(4 * scale, y + 1 * scale, w - 4 * scale, y + rowH - 1 * scale);
                paint.setColor(COL_ACCENT);
                canvas.drawRoundRect(rect, 4 * scale, 4 * scale, paint);
                text.setColor(Color.BLACK);
            } else {
                text.setColor(COL_FG);
            }

            // Index number doubles as the shortcut key.
            float baseline = y + rowH / 2 + 5 * scale;
            text.setColor(sel ? 0x99000000 : COL_DIM);
            text.setTextSize(11 * scale);
            canvas.drawText(String.valueOf(i + 1), 12 * scale, baseline, text);

            text.setTextSize(15 * scale);
            text.setColor(sel ? Color.BLACK : COL_FG);
            canvas.drawText(MENU[i], 30 * scale, baseline, text);
        }
    }

    private void drawDialer(Canvas canvas, float w, float top, float bottom) {
        float mid = (top + bottom) / 2;

        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        text.setTextSize(24 * scale);
        text.setColor(dialed.isEmpty() ? COL_DIM : COL_FG);
        String shown = dialed.isEmpty() ? "enter a number" : dialed;
        float tw = text.measureText(shown);
        canvas.drawText(shown, (w - tw) / 2, mid, text);

        text.setTextSize(9 * scale);
        text.setColor(COL_DIM);
        String hint = dialed.isEmpty() ? "0-9 to type" : "CALL to dial, BACK clears";
        float hw = text.measureText(hint);
        canvas.drawText(hint, (w - hw) / 2, mid + 20 * scale, text);
    }

    private void drawAbout(Canvas canvas, float w, float top, float bottom) {
        String[] lines = {
                "VortexOS shell",
                "stage 1",
                "",
                android.os.Build.MODEL,
                "android " + android.os.Build.VERSION.RELEASE,
                "sdk " + android.os.Build.VERSION.SDK_INT,
                "240x320  no touch",
        };
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        text.setTextSize(10 * scale);
        float y = top + 12 * scale;
        for (String line : lines) {
            text.setColor(line.isEmpty() ? COL_BG : COL_DIM);
            if (!line.isEmpty()) {
                canvas.drawText(line, 10 * scale, y, text);
            }
            y += 14 * scale;
        }
    }

    private void drawPlaceholder(Canvas canvas, float w, float top, float bottom) {
        float mid = (top + bottom) / 2;
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        text.setTextSize(12 * scale);
        text.setColor(COL_DIM);
        String msg = "not built yet";
        float tw = text.measureText(msg);
        canvas.drawText(msg, (w - tw) / 2, mid, text);

        text.setTextSize(9 * scale);
        String sub = "BACK to return";
        float sw = text.measureText(sub);
        canvas.drawText(sub, (w - sw) / 2, mid + 14 * scale, text);
    }

    private void drawClosed(Canvas canvas) {
        float w = getWidth();
        float h = getHeight();
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        text.setTextSize(11 * scale);
        text.setColor(COL_DIM);
        String t = clockFormat.format(new Date());
        canvas.drawText(t, (w - text.measureText(t)) / 2, h / 2, text);
    }

    private void drawFooter(Canvas canvas, float w, float top) {
        paint.setColor(COL_LINE);
        canvas.drawRect(0, top, w, top + 1 * scale, paint);

        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        text.setTextSize(8 * scale);
        text.setColor(COL_DIM);

        String line1;
        String line2;
        if (screen == Screen.HOME) {
            line1 = "1-6 jump   OK open";
            line2 = "MENU home";
        } else {
            line1 = "BACK return";
            line2 = "MENU home";
        }
        canvas.drawText(line1, 8 * scale, top + 12 * scale, text);
        canvas.drawText(line2, 8 * scale, top + 24 * scale, text);
    }
}
