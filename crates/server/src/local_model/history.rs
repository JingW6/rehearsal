//! The fidelity scheduler first sees dates only. Pair one outgoing message with
//! its next direct reply on the same source and thread. No inferred silence
//! from a partial mailbox. Only a claimed read may ask the rubric for labels.
use super::Model;
use judge::Verdict;
use kernel::nouns::{Event, EventId, Time, Value};
use learn::fidelity::{Case, Dates, Fidelity, Outcome};
use memory::Memory;
use scoring::observe;
use std::collections::{BTreeMap, BTreeSet};
use store::Db;

pub(super) struct Pair {
    pub dates: Dates,
    sent: Event,
    reply: Event,
    source: String,
}

pub(super) fn pairs(db: &Db, now: Time) -> Result<Vec<Pair>, String> {
    let world = crate::wire::world(db)?;
    let handles = crate::wire::handles(db, &world)?;
    let headers = db.read_sql(|c| {
        let mut sql = c.prepare(
            "SELECT id,at,recorded_at,json_extract(fields,'$.sender_id'),
              json_extract(fields,'$.recipients'),json_extract(fields,'$.thread_id'),
              json_extract(fields,'$.is_from_self'),json_extract(fields,'$.seen_via')
             FROM observed o WHERE o.type='message' AND o.at<=?1 AND o.recorded_at<=?1
               AND o.erased=0 AND o.deleted=0
               AND NOT EXISTS(SELECT 1 FROM observed v WHERE v.supersedes=o.id AND v.recorded_at<=?1)
             ORDER BY at,seq"
        )?;
        sql.query_map([now.0], |r|{
            let mut e=Event::draft("message",Time(r.get(1)?),vec![],BTreeMap::new());
            e.id=EventId::new(r.get::<_,String>(0)?);
            e.recorded_at=Time(r.get(2)?);
            for (i,name) in [(3,"sender_id"),(4,"recipients"),(5,"thread_id"),(7,"seen_via")] {
                if let Some(value)=r.get::<_,Option<String>>(i)? {
                    e.fields.insert(name.into(),Value::Text(value));
                }
            }
            if let Some(sent)=r.get::<_,Option<bool>>(6)? {
                e.fields.insert("is_from_self".into(),Value::Bool(sent));
            }
            Ok(e)
        })?.collect::<Result<Vec<_>,_>>()
    }).map_err(|_|"Cannot read message dates")?;
    let mut pending = BTreeMap::new();
    let mut out = vec![];
    for e in headers {
        let Some(thread) = observe::thread_of(&e) else {
            continue;
        };
        let Some(source) = observe::sources_of(&e).into_iter().next() else {
            continue;
        };
        let key = (source.clone(), thread.to_owned());
        let previous = pending.remove(&key);
        let recipients = observe::recipients(&e);
        let [to] = recipients.as_slice() else {
            continue;
        };
        let Some(sender) = e.fields.get("sender_id").and_then(Value::as_text) else {
            continue;
        };
        if observe::is_from_self(&e) {
            if let Some(person) = handles.owner(to)
                && advisor::rehearse::is_person(&world, person)
            {
                pending.insert(key, (e.clone(), person.clone(), observe::handle(sender)));
            }
        } else if let Some((sent, person, own)) = previous
            && *to == own
            && observe::sent_by(&e, &handles) == Some(&person)
            && e.at > sent.at
            && e.at.0.saturating_sub(sent.at.0) <= 2 * 86400
        {
            let dates = Dates {
                id: sent.id.to_string(),
                person,
                at: sent.at,
                known_at: e.recorded_at.max(sent.recorded_at).max(e.at),
                replied: true,
            };
            out.push(Pair {
                dates,
                sent,
                reply: e,
                source,
            });
        }
    }
    Ok(out)
}

pub(super) fn cases(model: &Model<'_>, now: Time) -> Result<Vec<Case>, String> {
    let db = model.db;
    let claimed: BTreeSet<_> = Fidelity::open(db)
        .and_then(|f| f.reads())
        .map_err(|_| "Cannot verify the read")?
        .into_iter()
        .filter(|r| r.at == now)
        .map(|r| r.person)
        .collect();
    let memory = Memory::open(db).map_err(|_| "Cannot read historical records")?;
    let judge = judge::Judge::new(&model.gateway, db, &memory, vec![model.rubric.clone()])
        .map_err(|_| "Cannot open stance rubric")?;
    let mut cases = vec![];
    for Pair {
        dates,
        sent,
        reply,
        source,
    } in pairs(db, now)?
    {
        if !claimed.contains(&dates.person) {
            continue;
        }
        let Some(question) = memory
            .record_text(&sent.id)
            .map_err(|_| "Cannot read stimulus")?
            .filter(|line| !line.text.trim().is_empty())
        else {
            continue;
        };
        let Some(stance) = judge
            .verdict(&model.rubric, &reply, Some(&sent), now)
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|s| (1..=5).contains(s))
        else {
            continue;
        };
        let delay = match reply.at.0 - sent.at.0 {
            ..=3600 => "hour",
            ..=86400 => "day",
            _ => "later",
        };
        let t = dates.at.0;
        cases.push(Case {
            id: dates.id,
            person: dates.person,
            at: dates.at,
            known_at: dates.known_at,
            source: kernel::nouns::SourceId::new(source),
            hour: t.rem_euclid(86400).div_euclid(3600) as u8,
            weekday: (t.div_euclid(86400) + 3).rem_euclid(7) as u8,
            // The correspondent's actual inbox load isn't visible here.
            load: 0.0,
            text: question.text,
            outcome: Outcome::Reply {
                delay: delay.into(),
                stance,
            },
        });
    }
    Ok(cases)
}
