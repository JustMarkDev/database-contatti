use super::*;

fn limits(sent: i64, bounced: i64) -> Limits {
    Limits {
        sent,
        bounced,
        room: 400,
        lot: SMALL_LOT,
    }
}

fn send(ready: usize, doubtful: usize) -> Step {
    Step::Send { ready, doubtful }
}

#[test]
fn lots_mix_few_doubtful_addresses_and_stop_before_the_limit() {
    assert_eq!(next_step(7_000, 500, 0, limits(0, 0)), send(96, 4));
    assert_eq!(next_step(7_000, 50, 0, limits(0, 0)), send(99, 1));
    assert_eq!(next_step(7_000, 500, 0, limits(300, 3)), send(99, 1));
    assert_eq!(next_step(7_000, 500, 0, limits(300, 6)), send(100, 0));
    assert_eq!(
        next_step(7_000, 500, 0, limits(300, 7)),
        Step::Wait(COOLING)
    );
    assert_eq!(
        next_step(7_000, 500, 0, limits(225, 19)),
        Step::Wait(COOLING)
    );
    assert_eq!(next_step(7_000, 500, 0, limits(5_000, 20)), send(96, 4));
    assert_eq!(next_step(0, 500, 0, limits(0, 0)), send(0, 7));
    assert_eq!(next_step(10, 0, 900, limits(0, 0)), Step::Wait(CHECKING));
    assert_eq!(next_step(10, 0, 0, limits(0, 0)), send(10, 0));
    assert_eq!(next_step(0, 0, 0, limits(0, 0)), Step::Done);
    let full = Limits {
        room: 0,
        ..limits(0, 0)
    };
    assert_eq!(next_step(10, 0, 0, full), Step::Wait(DAILY));
}

#[test]
fn no_lot_can_reach_ten_bounces_even_if_every_doubtful_one_fails() {
    for sent in [0, 100, 300, 500] {
        for bounced in 0..30 {
            for ready in [0, 1, 40, 100, 5_000] {
                for doubtful in [0, 3, 900] {
                    if let Step::Send {
                        ready: good,
                        doubtful: risky,
                    } = next_step(ready, doubtful, 0, limits(sent, bounced))
                    {
                        assert!(good + risky > 0 && good + risky <= SMALL_LOT);
                        assert!(good <= ready && risky <= doubtful);
                        assert!(bounced + (risky as i64) < 10);
                    }
                }
            }
        }
    }
}

#[test]
fn every_lot_takes_high_and_low_scores_together() {
    let rows: Vec<(String, String)> = (0..1_000)
        .map(|rank| (rank.to_string(), "institution".to_owned()))
        .collect();
    let picked: Vec<usize> = spread(&rows, 100)
        .iter()
        .map(|rank| rank.parse().unwrap())
        .collect();
    assert_eq!(picked.len(), 100);
    for band in 0..10 {
        let inside = picked.iter().filter(|rank| **rank / 100 == band).count();
        assert_eq!(inside, 10);
    }
    assert_eq!(spread(&rows[..3], 10), ["0", "1", "2"]);
    assert!(spread(&[], 4).is_empty());
}

fn queue_db() -> Connection {
    let mut db = crate::test_support::migrated_db();
    let recipients: Vec<(String, Kind)> = ["a", "b", "c", "d"]
        .iter()
        .map(|name| (format!("{name}@example.it"), Kind::Uploaded))
        .chain([("amico@example.it".to_owned(), Kind::Person)])
        .collect();
    enqueue(&mut db, "m1", &recipients).unwrap();
    db.execute("UPDATE email_delivery_queue SET score=75 WHERE score=0", [])
        .unwrap();
    db
}

fn check(db: &Connection, name: &str, status: &str, score: i64) {
    let email = format!("{name}@example.it");
    db.execute(
        "UPDATE email_checks SET status=?2 WHERE email=?1",
        params![email, status],
    )
    .unwrap();
    db.execute(
        "UPDATE email_delivery_queue SET score=?2 WHERE email=?1",
        params![email, score],
    )
    .unwrap();
}

fn names(rows: &[(String, String)]) -> Vec<&str> {
    rows.iter()
        .map(|(email, _)| email.split('@').next().unwrap())
        .collect()
}

fn pacing(mode: &str) -> CampaignPacingChoice {
    CampaignPacingChoice {
        mode: mode.to_owned(),
        per_day: Some(200),
        rate_share: None,
    }
}

#[test]
fn checks_decide_who_is_ready_doubtful_or_removed() {
    let db = queue_db();
    check(&db, "a", "valid", 40);
    check(&db, "b", "uncertain", 90);
    check(&db, "c", "uncertain", 47);
    check(&db, "d", "missing", 99);
    prune_queue(&db, "m1").unwrap();
    let now = pending(&db, "m1", false).unwrap();
    assert_eq!(names(&now.ready), ["b", "a"]);
    assert_eq!(names(&now.doubtful), ["c"]);
    assert_eq!(now.waiting, 1);
    let blocked = pending(&db, "m1", true).unwrap();
    assert_eq!(names(&blocked.ready), ["amico", "b", "a"]);
    assert_eq!(blocked.waiting, 0);
}

#[test]
fn a_delivery_starts_once_and_cancel_frees_who_got_nothing() {
    let mut db = queue_db();
    assert!(start(&db, "altra", &pacing("recommended")).is_err());
    start(&db, "m1", &pacing("perDay")).unwrap();
    assert!(start(&db, "m1", &pacing("perDay")).is_err());
    assert_eq!(deliveries(&db).unwrap()[0].per_day, Some(200));
    assert_eq!(launched_count(&db, "m1").unwrap(), 5);
    let first = ["a@example.it".to_owned(), "b@example.it".to_owned()];
    reserve_lot(&mut db, "m1", "m1", &first).unwrap();
    assert!(lot_ids(&db, "m1").unwrap().is_empty());
    assert_eq!(
        lot_emails(&db, "m1", "m1").unwrap(),
        [first.to_vec(), Vec::new(), Vec::new()]
    );
    lot_launched(&mut db, "m1", "m1", 1_000).unwrap();
    reserve_lot(&mut db, "m1", "m2", &["c@example.it".to_owned()]).unwrap();
    assert_eq!(sent_since(&db, None, 900).unwrap(), 2);
    assert_eq!(sent_since(&db, None, 1_100).unwrap(), 0);
    cancel_local(&mut db, "m1").unwrap();
    assert_eq!(deliveries(&db).unwrap()[0].state, "canceled");
    assert_eq!(launched_count(&db, "m1").unwrap(), 2);
    assert_eq!(lot_ids(&db, "m1").unwrap(), ["m1"]);
}

#[test]
fn a_failed_lot_goes_back_to_the_queue() {
    let mut db = queue_db();
    reserve_lot(&mut db, "m1", "m2", &["a@example.it".to_owned()]).unwrap();
    lot_launched(&mut db, "m1", "m2", 1_000).unwrap();
    close_lot(&mut db, "m2", true).unwrap();
    assert!(lots(&db, "m1").unwrap().is_empty());
    assert_eq!(pending(&db, "m1", true).unwrap().ready.len(), 5);
    reserve_lot(&mut db, "m1", "m3", &["a@example.it".to_owned()]).unwrap();
    lot_launched(&mut db, "m1", "m3", 1_000).unwrap();
    close_lot(&mut db, "m3", false).unwrap();
    assert!(lots(&db, "m1").unwrap()[0].settled);
    assert_eq!(pending(&db, "m1", true).unwrap().ready.len(), 4);
}

#[tokio::test]
async fn a_lot_already_sent_is_never_sent_again() {
    let (nightmail, server) =
        super::super::tests::paged_server([r#"{"id":"m2","state":"sending","draft":{}}"#]).await;
    send_lot(&nightmail, "m2", &[vec!["a@example.it".to_owned()]], 0.5)
        .await
        .unwrap();
    assert_eq!(server.await.unwrap(), ["/v1/campaigns/m2"]);
}

#[tokio::test]
async fn recipients_are_listed_across_lots() {
    let (nightmail, server) = super::super::tests::paged_server([
        r#"{"data":[{"id":"1","to":["a@example.it"],"status":"delivered"}],"nextCursor":null}"#,
        r#"{"data":[],"nextCursor":null}"#,
        r#"{"data":[{"id":"2","to":["b@example.it"],"status":"delivered"}],"nextCursor":"p|2"}"#,
    ])
    .await;
    let lots = ["m1", "m2", "m3"].map(str::to_owned);
    let first = recipients_across(&nightmail, &lots, None, None)
        .await
        .unwrap();
    assert_eq!(first.next_cursor.as_deref(), Some("1|"));
    let second = recipients_across(&nightmail, &lots, None, Some("1|"))
        .await
        .unwrap();
    assert_eq!(second.recipients[0].email, "b@example.it");
    assert_eq!(second.next_cursor.as_deref(), Some("2|p|2"));
    assert_eq!(server.await.unwrap().len(), 3);
}

#[test]
fn outcomes_are_in_when_almost_everything_is_settled() {
    let campaign = |delivered: i64, accepted: i64| {
        json!({ "counts": { "total": delivered + accepted,
            "byStatus": { "delivered": delivered, "accepted": accepted } } })
    };
    assert!(outcomes_in(&campaign(98, 2)));
    assert!(!outcomes_in(&campaign(90, 10)));
    assert!(!outcomes_in(
        &json!({ "counts": { "total": 0, "byStatus": {} } })
    ));
}

#[test]
fn lots_are_shown_as_one_campaign() {
    let mut db = queue_db();
    start(&db, "m1", &pacing("recommended")).unwrap();
    for (lot, email) in [("m1", "a@example.it"), ("m2", "b@example.it")] {
        reserve_lot(&mut db, "m1", lot, &[email.to_owned()]).unwrap();
        lot_launched(&mut db, "m1", lot, chrono::Utc::now().timestamp()).unwrap();
    }
    set_state(&db, "m1", "active", Some(COOLING)).unwrap();
    let lot = |id: &str, delivered: i64, bounced: i64| CampaignSummary {
        id: id.to_owned(),
        state: "done".to_owned(),
        counts: BTreeMap::from([
            ("delivered".to_owned(), delivered),
            ("bounced".to_owned(), bounced),
        ]),
        stats: Some(CampaignStats {
            accepted: delivered + bounced,
            delivered,
            bounced,
            ..CampaignStats::default()
        }),
        ..CampaignSummary::default()
    };
    let other = CampaignSummary {
        id: "vecchia".to_owned(),
        ..CampaignSummary::default()
    };
    let (shown, saved) = merge(
        vec![lot("m2", 0, 1), lot("m1", 1, 0), other.clone()],
        &groups(&db).unwrap(),
    );
    assert_eq!(saved.len(), 2);
    assert_eq!(shown.len(), 2);
    let main = &shown[0];
    assert_eq!((main.id.as_str(), main.state.as_str()), ("m1", "sending"));
    assert_eq!(main.recipients, Some(5));
    assert_eq!(main.waiting.as_deref(), Some(COOLING));
    assert_eq!(main.counts["bounced"], 1);
    assert_eq!(main.stats.as_ref().unwrap().bounce_rate, Some(0.5));
    save_results(&db, &saved).unwrap();
    let (later, _) = merge(vec![lot("m1", 1, 0), other], &groups(&db).unwrap());
    assert_eq!(later[0].counts["bounced"], 1);
    assert_eq!(later[1].id, "vecchia");
}

#[test]
fn next_lots_copy_the_message_without_the_old_list() {
    let parent = json!({ "draft": {
        "name": "Il Bullo", "subject": "Oggetto", "previewText": null,
        "audience": { "listId": "l1" },
    }});
    assert_eq!(
        lot_draft(&parent, 2),
        json!({ "name": "Il Bullo · 2", "subject": "Oggetto" })
    );
}

#[derive(Default)]
struct FakeCampaign {
    state: String,
    recipients: usize,
    bounced: usize,
}

#[derive(Default)]
struct FakeNightmail {
    campaigns: BTreeMap<String, FakeCampaign>,
    imported: usize,
    mailed: Vec<String>,
    sends: usize,
    bounce_next: usize,
    reject_send: bool,
}

type Shared = std::sync::Arc<std::sync::Mutex<FakeNightmail>>;

impl FakeNightmail {
    fn campaign(&self, id: &str) -> Value {
        let campaign = &self.campaigns[id];
        json!({
            "id": id, "state": campaign.state, "revision": 1,
            "draft": { "name": "Il Bullo", "subject": "Oggetto" },
            "counts": { "total": campaign.recipients, "byStatus": {
                "delivered": campaign.recipients - campaign.bounced,
                "bounced": campaign.bounced,
            } },
        })
    }

    fn answer(&mut self, method: &str, target: &str, body: &Value) -> (u16, Value) {
        let path = target.split('?').next().unwrap();
        let parts: Vec<&str> = path.trim_start_matches("/v1/").split('/').collect();
        let value = match (method, parts.as_slice()) {
            ("GET", ["sender-score"]) => {
                json!({ "state": "warmup", "needed": 500, "limit": { "daily": 500 } })
            }
            ("GET", ["emails"]) => {
                let bounced: usize = self.campaigns.values().map(|c| c.bounced).sum();
                json!({ "data": vec![json!({}); bounced], "nextCursor": null })
            }
            ("POST", ["campaigns"]) => {
                assert!(body.get("audience").is_none());
                let id = format!("m{}", self.campaigns.len() + 1);
                self.campaigns.insert(
                    id.clone(),
                    FakeCampaign {
                        state: "draft".to_owned(),
                        ..FakeCampaign::default()
                    },
                );
                self.campaign(&id)
            }
            ("POST", ["lists"]) => {
                self.imported = 0;
                json!({ "id": "lista" })
            }
            ("POST", ["contact-imports"]) => {
                let emails: Vec<String> = body["csv"]
                    .as_str()
                    .unwrap()
                    .lines()
                    .skip(1)
                    .map(str::to_owned)
                    .collect();
                self.imported += emails.len();
                self.mailed.extend(emails);
                json!({ "id": "importazione" })
            }
            ("POST", ["contact-imports", _, "commit"]) => json!({ "imported": 1 }),
            ("GET" | "PATCH", ["campaigns", id]) => self.campaign(id),
            ("GET", ["campaigns", _, "audience"]) => json!({}),
            ("POST", ["campaigns", id, "send"]) => {
                if self.reject_send {
                    return (
                        422,
                        json!({ "error": { "code": "X", "message": "Contenuto rifiutato" } }),
                    );
                }
                self.sends += 1;
                let (recipients, bounced) = (self.imported, self.bounce_next);
                let campaign = self.campaigns.get_mut(*id).unwrap();
                assert_eq!(campaign.state, "draft");
                *campaign = FakeCampaign {
                    state: "done".to_owned(),
                    recipients,
                    bounced,
                };
                json!({})
            }
            other => panic!("{other:?}"),
        };
        (200, value)
    }
}

async fn fake_nightmail() -> (Nightmail, Shared) {
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    let shared = Shared::default();
    shared.lock().unwrap().campaigns.insert(
        "m1".to_owned(),
        FakeCampaign {
            state: "draft".to_owned(),
            ..FakeCampaign::default()
        },
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let state = shared.clone();
    tokio::spawn(async move {
        loop {
            let (socket, _) = listener.accept().await.unwrap();
            let mut stream = BufReader::new(socket);
            let mut head = String::new();
            let mut length = 0;
            loop {
                let mut line = String::new();
                stream.read_line(&mut line).await.unwrap();
                if let Some(value) = line.to_lowercase().strip_prefix("content-length:") {
                    length = value.trim().parse().unwrap();
                }
                if line.trim().is_empty() {
                    break;
                }
                head.push_str(&line);
            }
            let mut body = vec![0; length];
            stream.read_exact(&mut body).await.unwrap();
            let body = serde_json::from_slice(&body).unwrap_or(Value::Null);
            let mut words = head.split_whitespace();
            let (method, target) = (words.next().unwrap(), words.next().unwrap());
            let (status, answer) = state.lock().unwrap().answer(method, target, &body);
            let answer = answer.to_string();
            let reply = format!(
                "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
                answer.len()
            );
            stream.get_mut().write_all(reply.as_bytes()).await.unwrap();
        }
    });
    (Nightmail::new(base, "chiave".to_owned()).unwrap(), shared)
}

fn file_store(good: usize, doubtful: usize) -> (Store, PathBuf) {
    let path = std::env::temp_dir().join(format!("consegna-{}.sqlite3", uuid::Uuid::new_v4()));
    let mut db = crate::test_support::migrated_db_at(&path);
    let recipients: Vec<(String, Kind)> = (0..good)
        .map(|n| (format!("buona{n}@example.it"), Kind::Uploaded))
        .chain((0..doubtful).map(|n| (format!("dubbia{n}@example.it"), Kind::Uploaded)))
        .collect();
    enqueue(&mut db, "m1", &recipients).unwrap();
    db.execute_batch(
        "UPDATE email_checks SET status=CASE WHEN email LIKE 'buona%' THEN 'valid' ELSE 'uncertain' END;
         UPDATE email_delivery_queue SET score=40;",
    )
    .unwrap();
    start(&db, "m1", &pacing("recommended")).unwrap();
    (Store::File(path.clone()), path)
}

async fn current(store: &Store) -> (String, Option<String>) {
    let delivery = store.run(|db| Ok(deliveries(db)?.remove(0))).await.unwrap();
    (delivery.state, delivery.note)
}

#[tokio::test]
async fn a_whole_campaign_goes_out_once_per_person() {
    let (nightmail, fake) = fake_nightmail().await;
    let (store, path) = file_store(230, 9);
    for _ in 0..12 {
        advance_all(&store, &nightmail).await.unwrap();
    }
    assert_eq!(current(&store).await.0, "done");
    let fake = fake.lock().unwrap();
    let unique: std::collections::HashSet<_> = fake.mailed.iter().collect();
    assert_eq!((fake.mailed.len(), unique.len()), (239, 239));
    assert!(fake.sends >= 3);
    assert!(fake.campaigns.values().all(|c| c.recipients <= SMALL_LOT));
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn bounces_stop_the_campaign_and_it_resumes_by_itself() {
    let (nightmail, fake) = fake_nightmail().await;
    let (store, path) = file_store(250, 0);
    fake.lock().unwrap().bounce_next = 8;
    for _ in 0..4 {
        advance_all(&store, &nightmail).await.unwrap();
    }
    assert_eq!(
        current(&store).await,
        ("active".to_owned(), Some(COOLING.to_owned()))
    );
    {
        let mut fake = fake.lock().unwrap();
        assert_eq!((fake.sends, fake.mailed.len()), (1, 100));
        fake.bounce_next = 0;
        fake.campaigns.get_mut("m1").unwrap().bounced = 0;
    }
    for _ in 0..4 {
        advance_all(&store, &nightmail).await.unwrap();
    }
    assert_eq!(current(&store).await.0, "done");
    assert_eq!(fake.lock().unwrap().mailed.len(), 250);
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn pause_resume_and_cancel_control_the_queue() {
    let (nightmail, fake) = fake_nightmail().await;
    let (store, path) = file_store(250, 0);
    advance_all(&store, &nightmail).await.unwrap();
    assert!(
        !control_in(&store, &nightmail, "altra", "pause")
            .await
            .unwrap()
    );
    assert!(control_in(&store, &nightmail, "m1", "pause").await.unwrap());
    for _ in 0..3 {
        advance_all(&store, &nightmail).await.unwrap();
    }
    assert_eq!(fake.lock().unwrap().sends, 1);
    control_in(&store, &nightmail, "m1", "resume")
        .await
        .unwrap();
    advance_all(&store, &nightmail).await.unwrap();
    assert_eq!(fake.lock().unwrap().sends, 2);
    control_in(&store, &nightmail, "m1", "cancel")
        .await
        .unwrap();
    for _ in 0..3 {
        advance_all(&store, &nightmail).await.unwrap();
    }
    assert_eq!(fake.lock().unwrap().sends, 2);
    assert_eq!(current(&store).await.0, "canceled");
    let mailed = store.run(|db| launched_count(db, "m1")).await.unwrap();
    assert_eq!(mailed, 200);
    std::fs::remove_file(path).unwrap();
}

#[tokio::test]
async fn a_refused_message_pauses_and_loses_nobody() {
    let (nightmail, fake) = fake_nightmail().await;
    let (store, path) = file_store(60, 0);
    fake.lock().unwrap().reject_send = true;
    for _ in 0..3 {
        advance_all(&store, &nightmail).await.unwrap();
    }
    let (state, note) = current(&store).await;
    assert_eq!(state, "paused");
    assert!(note.unwrap().contains("rifiutato"));
    {
        let mut fake = fake.lock().unwrap();
        assert_eq!(fake.sends, 0);
        fake.reject_send = false;
        fake.mailed.clear();
    }
    control_in(&store, &nightmail, "m1", "resume")
        .await
        .unwrap();
    for _ in 0..3 {
        advance_all(&store, &nightmail).await.unwrap();
    }
    assert_eq!(current(&store).await.0, "done");
    assert_eq!(fake.lock().unwrap().mailed.len(), 60);
    std::fs::remove_file(path).unwrap();
}
