use super::*;
use rusqlite::{Connection, OpenFlags};
impl Reader<'_> {
    pub(super) fn imessage(&self, from: &Cursor) -> Result<Batch, String> {
        self.local_messages(from).map_err(|_| {
            "Cannot read chat.db. Give Rehearsal Full Disk Access in macOS Settings, then sync again.".into()
        })
    }
    fn local_messages(&self, from: &Cursor) -> rusqlite::Result<Batch> {
        let db =
            Connection::open_with_flags(&self.config.address, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        let mut q = db.prepare(
            "SELECT m.ROWID, m.guid, m.date, m.is_from_me, m.text, h.id, c.chat_identifier
            FROM message m LEFT JOIN handle h ON h.ROWID=m.handle_id
            LEFT JOIN chat_message_join j ON j.message_id=m.ROWID
            LEFT JOIN chat c ON c.ROWID=j.chat_id
            WHERE m.ROWID>?1 ORDER BY m.ROWID",
        )?;
        let mut pos = from.position.parse::<i64>().unwrap_or_default();
        let mut rows = q.query([pos])?;
        let mut events = vec![];
        while let Some(row) = rows.next()? {
            pos = row.get(0)?;
            let Some(text) = row.get::<_, Option<String>>(4)? else {
                continue;
            };
            let date: i64 = row.get(2)?;
            let seconds = if date > 10_000_000_000 {
                date / 1_000_000_000
            } else {
                date
            };
            let sent: bool = row.get(3)?;
            let peer = row.get::<_, Option<String>>(5)?.unwrap_or_default();
            let chat = row
                .get::<_, Option<String>>(6)?
                .unwrap_or_else(|| peer.clone());
            let sender = if sent {
                self.config.account.clone()
            } else {
                peer
            };
            let mut msg = self.message(&chat, &sender, &text);
            if sent {
                msg.recipients.to = vec![chat];
            }
            events.push(self.event(
                from,
                &row.get::<_, String>(1)?,
                Time(seconds + 978307200),
                None,
                Body::Message(msg),
            ));
        }
        Ok((events, pos.to_string()))
    }
}
