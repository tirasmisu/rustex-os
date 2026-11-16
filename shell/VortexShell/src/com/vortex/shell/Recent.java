package com.vortex.shell;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.provider.CallLog;

import java.util.ArrayList;
import java.util.List;

/**
 * Call history.
 *
 * A dumbphone that cannot return a missed call is not a phone, so Recents is
 * part of the calling feature, not an extra.
 */
public final class Recent {

    private static final int LIMIT = 120;

    public static final class Entry {
        public final String number;
        public final String name;
        public final int type;      // CallLog.Calls.*_TYPE
        public final long date;

        Entry(String number, String name, int type, long date) {
            this.number = number == null ? "" : number;
            this.name = name == null ? "" : name.trim();
            this.type = type;
            this.date = date;
        }

        public String label() {
            return name.isEmpty() ? number : name;
        }

        /** Short direction marker, since a 240px row has no room for words. */
        public String marker() {
            switch (type) {
                case CallLog.Calls.INCOMING_TYPE:
                    return "in";
                case CallLog.Calls.OUTGOING_TYPE:
                    return "out";
                case CallLog.Calls.MISSED_TYPE:
                    return "MISSED";
                default:
                    return "";
            }
        }
    }

    private Recent() {
    }

    /** Newest first. Empty on missing permission, which callers must detect. */
    public static List<Entry> load(Context ctx) {
        List<Entry> out = new ArrayList<>();
        ContentResolver cr = ctx.getContentResolver();
        String[] proj = {
                CallLog.Calls.NUMBER,
                CallLog.Calls.CACHED_NAME,
                CallLog.Calls.TYPE,
                CallLog.Calls.DATE,
        };
        Cursor c = null;
        try {
            c = cr.query(CallLog.Calls.CONTENT_URI, proj, null, null,
                    CallLog.Calls.DATE + " DESC");
            if (c == null) {
                return out;
            }
            while (c.moveToNext() && out.size() < LIMIT) {
                out.add(new Entry(c.getString(0), c.getString(1),
                        c.getInt(2), c.getLong(3)));
            }
        } catch (SecurityException e) {
            // no READ_CALL_LOG
        } catch (Exception ignored) {
        } finally {
            if (c != null) {
                c.close();
            }
        }
        return out;
    }

    /** "14:32 today" style, compact enough for a narrow row. */
    public static String when(long millis) {
        long now = System.currentTimeMillis();
        long days = (now - millis) / 86400000L;
        java.util.Calendar cal = java.util.Calendar.getInstance();
        cal.setTimeInMillis(millis);
        String hhmm = String.format(java.util.Locale.US, "%02d:%02d",
                cal.get(java.util.Calendar.HOUR_OF_DAY),
                cal.get(java.util.Calendar.MINUTE));
        if (days <= 0) {
            return hhmm;
        }
        if (days == 1) {
            return "yday " + hhmm;
        }
        return String.format(java.util.Locale.US, "%02d/%02d %s",
                cal.get(java.util.Calendar.MONTH) + 1,
                cal.get(java.util.Calendar.DAY_OF_MONTH), hhmm);
    }
}
