#!/system/bin/sh
# Ground truth for what the shell should be displaying. Read-only.

CDB=/data/data/com.android.providers.contacts/databases/contacts2.db
SDB=/data/data/com.android.providers.telephony/databases/mmssms.db

if [ -r "$CDB" ]; then
    echo "raw_contacts      $(sqlite3 "$CDB" 'select count(*) from raw_contacts;' 2>/dev/null)"
    echo "phone numbers     $(sqlite3 "$CDB" 'select count(*) from data where mimetype_id=(select _id from mimetypes where mimetype=\"vnd.android.cursor.item/phone_v2\");' 2>/dev/null)"
    echo "with names        $(sqlite3 "$CDB" 'select count(*) from raw_contacts where display_name is not null and display_name != \"\";' 2>/dev/null)"
else
    echo "contacts db not readable"
fi

if [ -r "$SDB" ]; then
    echo "sms messages      $(sqlite3 "$SDB" 'select count(*) from sms;' 2>/dev/null)"
    echo "sms threads       $(sqlite3 "$SDB" 'select count(distinct thread_id) from sms;' 2>/dev/null)"
else
    echo "sms db not readable"
fi

echo "call log          $(sqlite3 /data/data/com.android.providers.contacts/databases/calllog.db 'select count(*) from calls;' 2>/dev/null)"
