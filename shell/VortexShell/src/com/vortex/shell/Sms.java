package com.vortex.shell;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.net.Uri;
import android.provider.Telephony;
import android.telephony.SmsManager;

import java.util.ArrayList;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;

/**
 * SMS reading and sending.
 *
 * Threads are derived from recent messages rather than queried from the
 * Telephony.Threads table, because Threads stores recipient ids that then need a
 * second lookup to become a phone number. Reading messages directly gives the
 * address, the body and the timestamp in one cursor.
 */
public final class Sms {

    /** Hard cap so a large message store cannot stall the UI. */
    private static final int RECENT_LIMIT = 400;

    public static final class Thread {
        public final long id;
        public final String address;
        public final String snippet;
        public final long date;

        Thread(long id, String address, String snippet, long date) {
            this.id = id;
            this.address = address;
            this.snippet = snippet == null ? "" : snippet;
            this.date = date;
        }
    }

    public static final class Msg {
        public final String body;
        public final long date;
        public final boolean inbound;

        Msg(String body, long date, boolean inbound) {
            this.body = body == null ? "" : body;
            this.date = date;
            this.inbound = inbound;
        }
    }

    private Sms() {
    }

    /** Most recent thread per conversation, newest first. */
    public static List<Thread> threads(Context ctx) {
        Map<Long, Thread> byThread = new LinkedHashMap<>();
        ContentResolver cr = ctx.getContentResolver();
        String[] proj = {
                "_id", "thread_id", "address", "body", "date", "type"
        };
        Cursor c = null;
        try {
            c = cr.query(Telephony.Sms.CONTENT_URI, proj, null, null, "date DESC");
            if (c == null) {
                return new ArrayList<>();
            }
            while (c.moveToNext() && byThread.size() < RECENT_LIMIT) {
                long tid = c.getLong(1);
                if (byThread.containsKey(tid)) {
                    continue;   // already captured this conversation's newest
                }
                String addr = c.getString(2);
                byThread.put(tid, new Thread(tid, addr == null ? "" : addr,
                        c.getString(3), c.getLong(4)));
            }
        } catch (SecurityException e) {
            // no READ_SMS
        } catch (Exception ignored) {
        } finally {
            if (c != null) {
                c.close();
            }
        }
        return new ArrayList<>(byThread.values());
    }

    /** Messages in one conversation, oldest first, so it reads naturally. */
    public static List<Msg> messages(Context ctx, long threadId) {
        List<Msg> out = new ArrayList<>();
        ContentResolver cr = ctx.getContentResolver();
        Uri uri = Uri.parse("content://sms");
        String[] proj = {"body", "date", "type"};
        Cursor c = null;
        try {
            c = cr.query(uri, proj, "thread_id = ?",
                    new String[]{String.valueOf(threadId)}, "date ASC");
            if (c == null) {
                return out;
            }
            while (c.moveToNext() && out.size() < 500) {
                int type = c.getInt(2);
                boolean inbound = type == Telephony.Sms.MESSAGE_TYPE_INBOX;
                out.add(new Msg(c.getString(0), c.getLong(1), inbound));
            }
        } catch (SecurityException e) {
            // no READ_SMS
        } catch (Exception ignored) {
        } finally {
            if (c != null) {
                c.close();
            }
        }
        return out;
    }

    /**
     * Send a message, splitting long bodies.
     *
     * @return null on success, or a short reason for failure
     */
    public static String send(Context ctx, String address, String body) {
        if (address == null || address.trim().isEmpty()) {
            return "no number";
        }
        if (body == null || body.trim().isEmpty()) {
            return "empty message";
        }
        try {
            SmsManager sm = SmsManager.getDefault();
            ArrayList<String> parts = sm.divideMessage(body);
            if (parts.size() > 1) {
                sm.sendMultipartTextMessage(address, null, parts, null, null);
            } else {
                sm.sendTextMessage(address, null, body, null, null);
            }
            return null;
        } catch (SecurityException e) {
            return "no SEND_SMS permission";
        } catch (Exception e) {
            return "send failed";
        }
    }

    /** Short display form of an address. */
    public static String label(Thread t) {
        if (t == null) {
            return "";
        }
        String a = t.address == null ? "" : t.address.trim();
        if (a.isEmpty()) {
            return "unknown";
        }
        return a;
    }
}
