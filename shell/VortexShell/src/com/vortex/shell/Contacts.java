package com.vortex.shell;

import android.content.ContentResolver;
import android.content.Context;
import android.database.Cursor;
import android.provider.ContactsContract;

import java.util.ArrayList;
import java.util.List;

/**
 * Contact lookup and keypad (T9) search.
 *
 * A numeric keypad can only type digits, so name search works the way every
 * dumbphone did it: map letters to their keypad digit and match on prefix.
 * "alice" and "25423" then find the same entry.
 */
public final class Contacts {

    /** Phone-keypad letters, indexed by digit. Mirrors MultiTap.KEYS. */
    private static final String[] KEY_DIGITS = {
            " ", ".,?!", "abc", "def", "ghi", "jkl", "mno", "pqrs", "tuv", "wxyz"
    };

    public static final class Entry {
        public final String name;
        public final String number;
        public final String t9;

        Entry(String name, String number) {
            this.name = name == null ? "" : name.trim();
            this.number = number == null ? "" : number.trim();
            this.t9 = toT9(this.name);
        }

        /** What to show: the name, or the number for unnamed contacts. */
        public String label() {
            return name.isEmpty() ? number : name;
        }
    }

    private Contacts() {
    }

    /**
     * Load all phone numbers. Returns an empty list if permission is missing --
     * callers must not treat empty as "no contacts exist".
     */
    public static List<Entry> load(Context ctx) {
        List<Entry> out = new ArrayList<>();
        ContentResolver cr = ctx.getContentResolver();
        String[] proj = {
                ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME,
                ContactsContract.CommonDataKinds.Phone.NUMBER,
        };
        Cursor c = null;
        try {
            c = cr.query(ContactsContract.CommonDataKinds.Phone.CONTENT_URI,
                    proj, null, null,
                    ContactsContract.CommonDataKinds.Phone.DISPLAY_NAME + " ASC");
            if (c == null) {
                return out;
            }
            while (c.moveToNext() && out.size() < 1000) {
                out.add(new Entry(c.getString(0), normalize(c.getString(1))));
            }
        } catch (SecurityException e) {
            // no READ_CONTACTS; an empty result is the only safe answer
        } catch (Exception ignored) {
        } finally {
            if (c != null) {
                c.close();
            }
        }
        return out;
    }

    /**
     * Filter by typed digits. An empty query returns the first entries so the
     * list is never blank.
     */
    public static List<Entry> search(List<Entry> all, String digits, int limit) {
        List<Entry> out = new ArrayList<>();
        if (all == null) {
            return out;
        }
        String q = digits == null ? "" : digits.trim();
        for (Entry e : all) {
            if (out.size() >= limit) {
                break;
            }
            if (q.isEmpty()) {
                out.add(e);
            } else if (e.t9.startsWith(q) || e.number.contains(q)) {
                out.add(e);
            }
        }
        return out;
    }

    /** Letters to keypad digits; everything else becomes space. */
    public static String toT9(String text) {
        if (text == null) {
            return "";
        }
        StringBuilder sb = new StringBuilder(text.length());
        for (int i = 0; i < text.length(); i++) {
            char ch = Character.toLowerCase(text.charAt(i));
            char d = ' ';
            for (int k = 2; k < KEY_DIGITS.length; k++) {
                if (KEY_DIGITS[k].indexOf(ch) >= 0) {
                    d = (char) ('0' + k);
                    break;
                }
            }
            if (ch == ' ' || ch == '-' || ch == '.') {
                d = '0';
            }
            sb.append(d);
        }
        return sb.toString();
    }

    /**
     * Keep a leading + and digits only, so dialing and matching behave.
     * MTK handsets report numbers in many formats; comparing raw strings
     * silently fails to match the same contact.
     */
    public static String normalize(String raw) {
        if (raw == null) {
            return "";
        }
        StringBuilder sb = new StringBuilder(raw.length());
        for (int i = 0; i < raw.length(); i++) {
            char ch = raw.charAt(i);
            if (ch >= '0' && ch <= '9') {
                sb.append(ch);
            } else if (ch == '+' && sb.length() == 0) {
                sb.append('+');
            }
        }
        return sb.toString();
    }
}
