package com.vortex.shell;

import android.Manifest;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Canvas;
import android.graphics.Color;
import android.graphics.Paint;
import android.graphics.RectF;
import android.graphics.Typeface;
import android.net.Uri;
import android.os.Handler;
import android.os.Looper;
import android.os.UserManager;
import android.provider.MediaStore;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;

import java.text.SimpleDateFormat;
import java.util.ArrayList;
import java.util.Date;
import java.util.List;
import java.util.Locale;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

/**
 * The whole Stage 1 UI, drawn by hand.
 *
 * Measured constraints: 240x320, no touchscreen, 12-key keypad. Only these keys
 * exist: 0-9, *, #, D-pad + center, soft-right, menu, back, call, hangup,
 * volume, power. KEY_CAMERA and KEY_STAR are never emitted by the hardware.
 *
 * All data access happens on a single background thread and is published back to
 * the UI thread. Nothing here blocks a key press on a database query.
 */
public class ShellView extends View {

    private static final String TAG = "VortexShell";

    private static final int DESIGN_W = 240;
    private static final int DESIGN_H = 320;

    private static final int COL_BG = 0xFF000000;
    private static final int COL_FG = 0xFFEDEDED;
    private static final int COL_DIM = 0xFF8A8A8A;
    private static final int COL_ACCENT = 0xFF4F9CF9;
    private static final int COL_LINE = 0xFF2A2A2A;
    private static final int COL_WARN = 0xFFE0703C;

    private enum Screen {
        HOME, DIALER, RECENTS, CONTACTS, MESSAGES, THREAD, COMPOSE, ABOUT
    }

    private static final String[] MENU = {
            "Dialer", "Messages", "Contacts", "Camera", "Recents", "About"
    };

    private static final int ROW_H = 24;

    private Screen screen = Screen.HOME;
    private Screen composeReturn = Screen.MESSAGES;

    private int selected = 0;
    private int scroll = 0;

    private int batteryPct = -1;
    private boolean charging = false;
    private boolean lidClosed = false;

    // Data
    private List<Contacts.Entry> contacts = new ArrayList<>();
    private List<Contacts.Entry> matches = new ArrayList<>();
    private List<Sms.Thread> threads = new ArrayList<>();
    private List<Sms.Msg> messages = new ArrayList<>();
    private List<Recent.Entry> recents = new ArrayList<>();

    private String dialed = "";
    private long openThreadId = -1;
    private String openAddress = "";
    private final MultiTap composer = new MultiTap();

    private String notice = "";
    private boolean loadedContacts = false;
    private boolean loadedThreads = false;
    private boolean loadedRecents = false;

    private float scale = 1f;
    private final Paint paint = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final Paint text = new Paint(Paint.ANTI_ALIAS_FLAG);
    private final RectF rect = new RectF();
    private final SimpleDateFormat clockFormat =
            new SimpleDateFormat("HH:mm", Locale.US);

    private final Handler handler = new Handler(Looper.getMainLooper());
    private final ExecutorService io = Executors.newSingleThreadExecutor();

    /**
     * The header shows a clock, but nothing redraws the view on its own, so the
     * time would freeze at whatever it showed when first drawn (measured:
     * BufferQueue ~0.06 fps). One invalidate per minute is enough and costs
     * almost nothing on a 1000 mAh battery.
     */
    private final Runnable minuteTick = new Runnable() {
        @Override
        public void run() {
            invalidate();
            scheduleMinuteTick();
        }
    };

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
                screen = Screen.HOME;
            }
            invalidate();
        }
    }

    public void onShown() {
        requestFocus();
        scheduleMinuteTick();
        refreshData();
        invalidate();
    }

    /** Drop everything loaded so far and fetch it again (permissions, unlock). */
    public void reloadData() {
        loadedContacts = false;
        loadedThreads = false;
        loadedRecents = false;
        refreshData();
    }

    @Override
    protected void onDetachedFromWindow() {
        handler.removeCallbacks(minuteTick);
        super.onDetachedFromWindow();
    }

    private void scheduleMinuteTick() {
        handler.removeCallbacks(minuteTick);
        long now = System.currentTimeMillis();
        handler.postDelayed(minuteTick, 60000L - (now % 60000L) + 250L);
    }

    private boolean has(String perm) {
        return getContext().checkSelfPermission(perm)
                == PackageManager.PERMISSION_GRANTED;
    }

    // ---- data loading ------------------------------------------------------

    /** Reload whatever the current screen needs, off the UI thread. */
    private void refreshData() {
        final Context ctx = getContext().getApplicationContext();

        // The shell is direct-boot aware so it can be Home before the user's
        // storage is unlocked. Contacts and the call log live in that storage:
        // querying now returns nothing, and caching that empty answer would
        // stick until the next permission change. MainActivity reloads on
        // ACTION_USER_UNLOCKED instead.
        UserManager um = ctx.getSystemService(UserManager.class);
        if (um != null && !um.isUserUnlocked()) {
            invalidate();
            return;
        }

        final boolean wantContacts = !loadedContacts && has(Manifest.permission.READ_CONTACTS);
        final boolean wantThreads = !loadedThreads && has(Manifest.permission.READ_SMS);
        final boolean wantRecents = !loadedRecents && has(Manifest.permission.READ_CALL_LOG);

        if (!wantContacts && !wantThreads && !wantRecents) {
            notice = permissionNotice();
            invalidate();
            return;
        }

        io.execute(new Runnable() {
            @Override
            public void run() {
                final List<Contacts.Entry> c = wantContacts ? Contacts.load(ctx) : null;
                final List<Sms.Thread> t = wantThreads ? Sms.threads(ctx) : null;
                final List<Recent.Entry> r = wantRecents ? Recent.load(ctx) : null;
                handler.post(new Runnable() {
                    @Override
                    public void run() {
                        if (c != null) {
                            contacts = c;
                            loadedContacts = true;
                            rebuildMatches();
                        }
                        if (t != null) {
                            threads = t;
                            loadedThreads = true;
                        }
                        if (r != null) {
                            recents = r;
                            loadedRecents = true;
                        }
                        Log.d(TAG, "loaded contacts=" + contacts.size()
                                + " threads=" + threads.size()
                                + " recents=" + recents.size());
                        notice = permissionNotice();
                        invalidate();
                    }
                });
            }
        });
    }

    private String permissionNotice() {
        boolean c = has(Manifest.permission.READ_CONTACTS);
        boolean s = has(Manifest.permission.READ_SMS);
        if (c && s) {
            return "";
        }
        if (!c && !s) {
            return "contacts + sms permission needed";
        }
        return c ? "sms permission needed" : "contacts permission needed";
    }

    private void rebuildMatches() {
        matches = Contacts.search(contacts, dialed, 8);
        Log.d(TAG, "dial=\"" + dialed + "\" matches=" + matches.size()
                + (matches.isEmpty() ? "" : " first=" + matches.get(0).label()
                + "/" + matches.get(0).number));
    }

    private void loadMessages(final long threadId) {
        final Context ctx = getContext().getApplicationContext();
        io.execute(new Runnable() {
            @Override
            public void run() {
                final List<Sms.Msg> m = Sms.messages(ctx, threadId);
                handler.post(new Runnable() {
                    @Override
                    public void run() {
                        if (screen == Screen.THREAD && openThreadId == threadId) {
                            messages = m;
                            invalidate();
                        }
                    }
                });
            }
        });
    }

    // ---- input -------------------------------------------------------------

    public boolean handleKey(int keyCode) {
        Log.d(TAG, "key " + keyCode + " on " + screen);
        if (lidClosed) {
            // Self-healing open. ALT_RIGHT is not reliably delivered (measured),
            // and a key can only be pressed by someone looking at the screen.
            lidClosed = false;
            screen = Screen.HOME;
            invalidate();
            return true;
        }

        // COMPOSE owns the digit keys, so handle it before generic routing.
        if (screen == Screen.COMPOSE) {
            return handleComposeKey(keyCode);
        }

        switch (keyCode) {
            case KeyEvent.KEYCODE_DPAD_UP:
                move(-1);
                return true;
            case KeyEvent.KEYCODE_DPAD_DOWN:
                move(1);
                return true;
            case KeyEvent.KEYCODE_DPAD_CENTER:
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER:
                activate();
                return true;
            case KeyEvent.KEYCODE_BACK:
                return goBack();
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

    private boolean handleComposeKey(int keyCode) {
        switch (keyCode) {
            case KeyEvent.KEYCODE_DPAD_CENTER:
            case KeyEvent.KEYCODE_ENTER:
            case KeyEvent.KEYCODE_NUMPAD_ENTER:
                sendComposed();
                return true;
            case KeyEvent.KEYCODE_BACK:
                screen = composeReturn;
                invalidate();
                return true;
            case KeyEvent.KEYCODE_MENU:
            case KeyEvent.KEYCODE_SOFT_RIGHT:
                goHome();
                return true;
        }
        char d = digitFor(keyCode);
        if (d != 0) {
            composer.press(d, System.currentTimeMillis());
            Log.d(TAG, "compose=\"" + composer.text() + "\"");
            invalidate();
            return true;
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
                rebuildMatches();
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

    private boolean goBack() {
        switch (screen) {
            case HOME:
                return false;   // let the system handle the root
            case DIALER:
                if (!dialed.isEmpty()) {
                    dialed = "";
                    rebuildMatches();
                    invalidate();
                    return true;
                }
                goHome();
                return true;
            case COMPOSE:
                screen = composeReturn;
                invalidate();
                return true;
            case THREAD:
                screen = Screen.MESSAGES;
                selected = 0;
                scroll = 0;
                invalidate();
                return true;
            default:
                goHome();
                return true;
        }
    }

    private void move(int delta) {
        int count = itemCount();
        if (count == 0) {
            return;
        }
        selected = (selected + delta + count) % count;
        if (screen == Screen.THREAD) {
            // newest at the bottom; keep selection in range as list grows
            selected = Math.min(selected, Math.max(0, messages.size() - 1));
        }
        ensureVisible();
        invalidate();
    }

    private int itemCount() {
        switch (screen) {
            case HOME:
                return MENU.length;
            case CONTACTS:
                return contacts.size();
            case RECENTS:
                return recents.size();
            case MESSAGES:
                return threads.size();
            case THREAD:
                return messages.size();
            case DIALER:
                return matches.size();
            default:
                return 0;
        }
    }

    private void ensureVisible() {
        int visible = Math.max(1, (int) ((getHeight() - 24 * scale - 34 * scale)
                / (ROW_H * scale)));
        if (selected < scroll) {
            scroll = selected;
        } else if (selected >= scroll + visible) {
            scroll = selected - visible + 1;
        }
        if (scroll < 0) {
            scroll = 0;
        }
    }

    private void activate() {
        Log.d(TAG, "activate on " + screen + " sel=" + selected
                + " count=" + itemCount());
        switch (screen) {
            case HOME:
                openMenuItem(selected);
                break;
            case CONTACTS:
                if (selected < contacts.size()) {
                    callNumber(contacts.get(selected).number);
                }
                break;
            case RECENTS:
                if (selected < recents.size()) {
                    callNumber(recents.get(selected).number);
                }
                break;
            case MESSAGES:
                if (selected < threads.size()) {
                    openThread(threads.get(selected));
                }
                break;
            case THREAD:
                beginCompose();
                break;
            case DIALER:
                if (!matches.isEmpty() && selected < matches.size()) {
                    callNumber(matches.get(selected).number);
                }
                break;
        }
    }

    private void openMenuItem(int index) {
        switch (index) {
            case 0:
                screen = Screen.DIALER;
                selected = 0;
                scroll = 0;
                break;
            case 1:
                screen = Screen.MESSAGES;
                selected = 0;
                scroll = 0;
                refreshData();
                break;
            case 2:
                screen = Screen.CONTACTS;
                selected = 0;
                scroll = 0;
                refreshData();
                break;
            case 3:
                launchCamera();
                return;
            case 4:
                screen = Screen.RECENTS;
                selected = 0;
                scroll = 0;
                refreshData();
                break;
            default:
                screen = Screen.ABOUT;
                selected = 0;
                scroll = 0;
                break;
        }
        Log.d(TAG, "-> " + screen + " (menu " + index + ")");
        invalidate();
    }

    private void launchCamera() {
        // Stage 1 uses the platform camera app: the ISP pipeline behind it is
        // vendor code, so the useful thing to own is the UI, not the sensor.
        try {
            Intent i = new Intent(MediaStore.INTENT_ACTION_STILL_IMAGE_CAMERA);
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            getContext().startActivity(i);
        } catch (Exception e) {
            notice = "no camera app";
            invalidate();
        }
    }

    private void openThread(Sms.Thread t) {
        openThreadId = t.id;
        openAddress = t.address;
        messages = new ArrayList<>();
        screen = Screen.THREAD;
        selected = 0;
        scroll = 0;
        Log.d(TAG, "open thread " + t.id + " addr=" + t.address);
        loadMessages(t.id);
        invalidate();
    }

    private void beginCompose() {
        composer.clear();
        composeReturn = Screen.THREAD;
        screen = Screen.COMPOSE;
        invalidate();
    }

    private void sendComposed() {
        final String body = composer.text();
        if (body.trim().isEmpty()) {
            return;
        }
        final String addr = openAddress;
        final long tid = openThreadId;
        notice = "sending...";
        invalidate();
        io.execute(new Runnable() {
            @Override
            public void run() {
                final String err = Sms.send(getContext().getApplicationContext(), addr, body);
                handler.post(new Runnable() {
                    @Override
                    public void run() {
                        if (err == null) {
                            composer.clear();
                            notice = "";
                            screen = Screen.THREAD;
                            loadMessages(tid);
                        } else {
                            notice = err;
                        }
                        invalidate();
                    }
                });
            }
        });
    }

    private void callNumber(String number) {
        if (number == null || number.trim().isEmpty()) {
            return;
        }
        try {
            Intent i = new Intent(Intent.ACTION_DIAL,
                    Uri.parse("tel:" + Contacts.normalize(number)));
            i.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            getContext().startActivity(i);
        } catch (Exception e) {
            notice = "no dialer";
            invalidate();
        }
    }

    private boolean onCallKey() {
        if (screen == Screen.DIALER && !dialed.isEmpty()) {
            callNumber(dialed);
            return true;
        }
        if (screen == Screen.CONTACTS && selected < contacts.size()) {
            callNumber(contacts.get(selected).number);
            return true;
        }
        if (screen == Screen.RECENTS && selected < recents.size()) {
            callNumber(recents.get(selected).number);
            return true;
        }
        return true;
    }

    private void goHome() {
        screen = Screen.HOME;
        selected = 0;
        scroll = 0;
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
        float top = headerH;
        float bottom = getHeight() - footerH;

        drawHeader(canvas, w, headerH);

        switch (screen) {
            case HOME:
                drawMenu(canvas, w, top, bottom);
                break;
            case DIALER:
                drawDialer(canvas, w, top, bottom);
                break;
            case CONTACTS:
                drawContacts(canvas, w, top, bottom);
                break;
            case RECENTS:
                drawRecents(canvas, w, top, bottom);
                break;
            case MESSAGES:
                drawThreads(canvas, w, top, bottom);
                break;
            case THREAD:
                drawThread(canvas, w, top, bottom);
                break;
            case COMPOSE:
                drawCompose(canvas, w, top, bottom);
                break;
            case ABOUT:
                drawAbout(canvas, w, top, bottom);
                break;
        }

        drawFooter(canvas, w, bottom);
    }

    private String title() {
        switch (screen) {
            case HOME: return "SHELL";
            case DIALER: return "DIALER";
            case CONTACTS: return "CONTACTS";
            case RECENTS: return "RECENTS";
            case MESSAGES: return "MESSAGES";
            case THREAD: return "MESSAGE";
            case COMPOSE: return "REPLY";
            case ABOUT: return "ABOUT";
            default: return "SHELL";
        }
    }

    private void drawHeader(Canvas canvas, float w, float h) {
        paint.setColor(COL_LINE);
        canvas.drawRect(0, h - 1, w, h, paint);

        text.setColor(COL_FG);
        text.setTextSize(11 * scale);
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.BOLD));
        canvas.drawText(title(), 8 * scale, h - 8 * scale, text);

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

    private void drawMenu(Canvas canvas, float w, float top, float bottom) {
        float rowH = (bottom - top) / MENU.length;
        for (int i = 0; i < MENU.length; i++) {
            float y = top + i * rowH;
            boolean sel = i == selected;
            if (sel) {
                rect.set(4 * scale, y + 1 * scale, w - 4 * scale, y + rowH - 1 * scale);
                paint.setColor(COL_ACCENT);
                canvas.drawRoundRect(rect, 4 * scale, 4 * scale, paint);
            }
            float baseline = y + rowH / 2 + 5 * scale;
            text.setTextSize(11 * scale);
            text.setColor(sel ? 0x99000000 : COL_DIM);
            canvas.drawText(String.valueOf(i + 1), 12 * scale, baseline, text);
            text.setTextSize(15 * scale);
            text.setColor(sel ? Color.BLACK : COL_FG);
            canvas.drawText(MENU[i], 30 * scale, baseline, text);
        }
    }

    /** Draw a scrolling list of two-line rows. */
    private void drawRows(Canvas canvas, float w, float top, float bottom,
                          List<String[]> rows, int sel, int first, float rowH) {
        int visible = Math.max(1, (int) ((bottom - top) / rowH));
        text.setTypeface(Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL));

        for (int i = 0; i < visible; i++) {
            int idx = first + i;
            if (idx >= rows.size()) {
                break;
            }
            float y = top + i * rowH;
            boolean isSel = idx == sel;
            if (isSel) {
                rect.set(2 * scale, y, w - 2 * scale, y + rowH - 1 * scale);
                paint.setColor(COL_ACCENT);
                canvas.drawRoundRect(rect, 3 * scale, 3 * scale, paint);
            }
            String[] r = rows.get(idx);

            text.setTextSize(11 * scale);
            text.setColor(isSel ? Color.BLACK : COL_FG);
            canvas.drawText(clip(r[0], w - 14 * scale, text), 8 * scale,
                    y + 10 * scale, text);

            if (r[1] != null && !r[1].isEmpty()) {
                text.setTextSize(8 * scale);
                text.setColor(isSel ? 0xCC000000 : COL_DIM);
                canvas.drawText(clip(r[1], w - 14 * scale, text), 8 * scale,
                        y + 19 * scale, text);
            }

            if (!isSel) {
                paint.setColor(COL_LINE);
                canvas.drawRect(6 * scale, y + rowH - 1, w - 6 * scale, y + rowH, paint);
            }
        }

        // scroll indicator, only when there is more than one page
        if (rows.size() > visible) {
            float trackTop = top + 2 * scale;
            float trackH = bottom - top - 4 * scale;
            float h = Math.max(8 * scale, trackH * visible / rows.size());
            float y0 = trackTop + trackH * first / rows.size();
            paint.setColor(0x55FFFFFF);
            canvas.drawRect(w - 3 * scale, y0, w - 1 * scale, y0 + h, paint);
        }
    }

    private void drawDialer(Canvas canvas, float w, float top, float bottom) {
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        text.setTextSize(18 * scale);
        text.setColor(dialed.isEmpty() ? COL_DIM : COL_FG);
        String shown = dialed.isEmpty() ? "enter number" : dialed;
        canvas.drawText(clip(shown, w - 16 * scale, text), 8 * scale,
                top + 20 * scale, text);

        paint.setColor(COL_LINE);
        canvas.drawRect(8 * scale, top + 26 * scale, w - 8 * scale, top + 27 * scale, paint);

        // Contact matches beneath the number: type letters' digits to search.
        List<String[]> rows = new ArrayList<>();
        for (Contacts.Entry e : matches) {
            rows.add(new String[]{e.label(), e.number});
        }
        if (rows.isEmpty()) {
            text.setTextSize(9 * scale);
            text.setColor(COL_DIM);
            String msg = dialed.isEmpty() ? "digits also match contacts"
                    : "no match";
            canvas.drawText(msg, 8 * scale, top + 42 * scale, text);
            return;
        }
        drawRows(canvas, w, top + 30 * scale, bottom, rows, selected, scroll,
                ROW_H * scale);
    }

    private void drawContacts(Canvas canvas, float w, float top, float bottom) {
        if (!has(Manifest.permission.READ_CONTACTS)) {
            drawNotice(canvas, w, top, bottom, "contacts permission needed");
            return;
        }
        if (contacts.isEmpty()) {
            drawNotice(canvas, w, top, bottom,
                    loadedContacts ? "no contacts on device" : "loading...");
            return;
        }
        List<String[]> rows = new ArrayList<>();
        for (Contacts.Entry e : contacts) {
            rows.add(new String[]{e.label(), e.number});
        }
        drawRows(canvas, w, top, bottom, rows, selected, scroll, ROW_H * scale);
    }

    private void drawRecents(Canvas canvas, float w, float top, float bottom) {
        if (!has(Manifest.permission.READ_CALL_LOG)) {
            drawNotice(canvas, w, top, bottom, "call log permission needed");
            return;
        }
        if (recents.isEmpty()) {
            drawNotice(canvas, w, top, bottom,
                    loadedRecents ? "no calls" : "loading...");
            return;
        }
        List<String[]> rows = new ArrayList<>();
        for (Recent.Entry e : recents) {
            String marker = e.marker();
            String when = Recent.when(e.date);
            String sub = marker.isEmpty() ? when : marker + "  " + when;
            rows.add(new String[]{e.label(), sub});
        }
        drawRows(canvas, w, top, bottom, rows, selected, scroll, ROW_H * scale);
    }

    private void drawThreads(Canvas canvas, float w, float top, float bottom) {        if (!has(Manifest.permission.READ_SMS)) {
            drawNotice(canvas, w, top, bottom, "sms permission needed");
            return;
        }
        if (threads.isEmpty()) {
            drawNotice(canvas, w, top, bottom,
                    loadedThreads ? "no messages" : "loading...");
            return;
        }
        List<String[]> rows = new ArrayList<>();
        for (Sms.Thread t : threads) {
            rows.add(new String[]{Sms.label(t), t.snippet.replace('\n', ' ')});
        }
        drawRows(canvas, w, top, bottom, rows, selected, scroll, ROW_H * scale);
    }

    private void drawThread(Canvas canvas, float w, float top, float bottom) {
        if (messages.isEmpty()) {
            drawNotice(canvas, w, top, bottom, "no messages");
            return;
        }
        // Show the tail of the conversation: newest is what matters, and the
        // D-pad can scroll up to older ones.
        int visible = Math.max(1, (int) ((bottom - top) / (ROW_H * scale)));
        int first = Math.max(0, messages.size() - visible);
        text.setTypeface(Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL));
        for (int i = 0; i < visible && first + i < messages.size(); i++) {
            Sms.Msg m = messages.get(first + i);
            float y = top + i * ROW_H * scale;
            text.setTextSize(9 * scale);
            text.setColor(m.inbound ? COL_FG : COL_ACCENT);
            String prefix = m.inbound ? "" : "> ";
            canvas.drawText(clip(prefix + m.body.replace('\n', ' '),
                    w - 14 * scale, text), 8 * scale, y + 13 * scale, text);
        }
    }

    private void drawCompose(Canvas canvas, float w, float top, float bottom) {
        text.setTypeface(Typeface.create(Typeface.SANS_SERIF, Typeface.NORMAL));
        text.setTextSize(11 * scale);
        text.setColor(COL_FG);

        String body = composer.text();
        float y = top + 14 * scale;
        int perLine = 26;
        for (int i = 0; i < body.length() && y < bottom - 20 * scale; i += perLine) {
            String line = body.substring(i, Math.min(body.length(), i + perLine));
            canvas.drawText(line, 8 * scale, y, text);
            y += 14 * scale;
        }
        if (body.isEmpty()) {
            text.setColor(COL_DIM);
            canvas.drawText("type with the keypad", 8 * scale, top + 14 * scale, text);
            text.setTextSize(8 * scale);
            canvas.drawText("0 space  * delete", 8 * scale, top + 30 * scale, text);
        }
    }

    private void drawAbout(Canvas canvas, float w, float top, float bottom) {
        String[] lines = {
                "VortexOS shell",
                "stage 1",
                "",
                android.os.Build.MODEL,
                "android " + android.os.Build.VERSION.RELEASE,
                "sdk " + android.os.Build.VERSION.SDK_INT,
                "",
                "contacts " + contacts.size(),
                "threads " + threads.size(),
                "calls " + recents.size(),
        };
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        text.setTextSize(10 * scale);
        float y = top + 12 * scale;
        for (String line : lines) {
            if (!line.isEmpty()) {
                text.setColor(COL_DIM);
                canvas.drawText(line, 10 * scale, y, text);
            }
            y += 14 * scale;
        }
    }

    private void drawNotice(Canvas canvas, float w, float top, float bottom,
                            String msg) {
        text.setTypeface(Typeface.create(Typeface.MONOSPACE, Typeface.NORMAL));
        text.setTextSize(10 * scale);
        text.setColor(COL_WARN);
        float tw = text.measureText(msg);
        canvas.drawText(msg, Math.max(6 * scale, (w - tw) / 2),
                (top + bottom) / 2, text);
        text.setTextSize(8 * scale);
        text.setColor(COL_DIM);
        String sub = "BACK to return";
        float sw = text.measureText(sub);
        canvas.drawText(sub, (w - sw) / 2, (top + bottom) / 2 + 16 * scale, text);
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

        String line1;
        String line2;
        if (!notice.isEmpty()) {
            line1 = notice;
            line2 = "";
        } else {
            switch (screen) {
                case HOME:
                    line1 = "1-6 jump   OK open";
                    line2 = "MENU home";
                    break;
                case DIALER:
                    line1 = "CALL to dial";
                    line2 = "BACK clear";
                    break;
                case CONTACTS:
                    line1 = "OK or CALL to call";
                    line2 = "BACK return";
                    break;
                case RECENTS:
                    line1 = "OK or CALL to call back";
                    line2 = "BACK return";
                    break;
                case MESSAGES:
                    line1 = "OK open thread";
                    line2 = "BACK return";
                    break;
                case THREAD:
                    line1 = "OK to reply";
                    line2 = "BACK threads";
                    break;
                case COMPOSE:
                    line1 = "OK send   * delete";
                    line2 = "BACK cancel";
                    break;
                default:
                    line1 = "BACK return";
                    line2 = "";
                    break;
            }
        }
        text.setColor(notice.isEmpty() ? COL_DIM : COL_WARN);
        canvas.drawText(line1, 8 * scale, top + 12 * scale, text);
        if (!line2.isEmpty()) {
            text.setColor(COL_DIM);
            canvas.drawText(line2, 8 * scale, top + 24 * scale, text);
        }
    }

    /** Ellipsize to fit the given width. */
    private static String clip(String s, float maxWidth, Paint p) {
        if (s == null) {
            return "";
        }
        if (p.measureText(s) <= maxWidth) {
            return s;
        }
        String ell = "...";
        int lo = 0;
        int hi = s.length();
        while (lo < hi) {
            int mid = (lo + hi + 1) / 2;
            if (p.measureText(s.substring(0, mid) + ell) <= maxWidth) {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        return s.substring(0, lo) + ell;
    }
}
