package com.vortex.shell;

/**
 * Multi-tap text entry: the original way to type on a 12-key phone.
 *
 * Pressing a key repeatedly cycles through its letters; pausing (or pressing a
 * different key) commits and starts a new character. There is no timer and no
 * background thread: cycling is decided by comparing timestamps at key-down,
 * so an idle screen costs nothing and a missed tick cannot corrupt the text.
 *
 *   2 abc   3 def   4 ghi   5 jkl   6 mno   7 pqrs   8 tuv   9 wxyz
 *   0 space   1 punctuation   * backspace
 */
public final class MultiTap {

    /** Characters per digit. '*' is handled separately as backspace. */
    private static final String[] KEYS = {
            " 0", "1.,?!", "abc", "def", "ghi", "jkl",
            "mno", "pqrs", "tuv", "wxyz"
    };

    /** Window in which a repeat press cycles instead of starting a new letter. */
    private static final long CYCLE_MS = 900;

    private final StringBuilder text = new StringBuilder();
    private int lastDigit = -1;
    private int cycle = 0;
    private long lastTime = 0;
    private int cursor = 0;

    public String text() {
        return text.toString();
    }

    public boolean isEmpty() {
        return text.length() == 0;
    }

    public void clear() {
        text.setLength(0);
        cursor = 0;
        lastDigit = -1;
        cycle = 0;
    }

    /** Append a character for a numeric key press. */
    public boolean press(char digitChar, long now) {
        if (digitChar == '*') {
            return backspace();
        }
        int d = digitChar - '0';
        if (d < 0 || d > 9) {
            return false;
        }
        String chars = KEYS[d];
        boolean cycling = lastDigit == d && (now - lastTime) < CYCLE_MS;

        if (cycling && text.length() > 0 && cursor == text.length()) {
            // Replace the character we just placed with the next on this key.
            text.deleteCharAt(text.length() - 1);
            cycle = (cycle + 1) % chars.length();
        } else {
            cycle = 0;
        }

        text.append(chars.charAt(cycle));
        cursor = text.length();
        lastDigit = d;
        lastTime = now;
        return true;
    }

    /** '*' deletes the last character; returns false when there is nothing to delete. */
    public boolean backspace() {
        lastDigit = -1;
        cycle = 0;
        if (text.length() == 0) {
            return false;
        }
        text.deleteCharAt(text.length() - 1);
        cursor = text.length();
        return true;
    }
}
