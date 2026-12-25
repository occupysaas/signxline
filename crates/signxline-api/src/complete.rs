//! Completion takes one snapshot, builds and seals outside the database,
//! then publishes the entire set under the envelope lock. A changed version
//! or audit head invalidates the certificate and every document.

use crate::state::ApiState;
use crate::{
    render::{Drawn, FileJob, Meta, Part},
    write::{Change, Fresh, Target, Writer, audit_effect, audit_rows, routed},
};
use anyhow::{Context, Result, ensure};
use aws_lc_rs::hmac;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};
use signxline_certificate as cert;
use signxline_core::{
    EnvelopeId,
    connect::net_events,
    crypto::KeyRing,
    envelope::{Action, EnvelopeState, EnvelopeStatus, apply},
    layout::{self, TabBox},
    mail::MailKind,
    tabs::{DEFAULT_FONT_POINTS, TabType},
};
use signxline_fonts::Fonts;
use signxline_oauth::random;
use signxline_seal::{Keys, SealError, SealIdentity};
use signxline_store::{
    Account, AuditEventRow, BlobMeta, Blobs, DELIVER_MAIL_KIND, DELIVER_MAIL_MAX_ATTEMPTS,
    DownloadLink, DownloadTarget, MailRow, MailStatus, MailTarget, NewJob, PageRow, RecipientAt,
    RecipientRow, SealedFile, SealedKind, Store, TabKind, TabRow, Tx, User,
};
use std::collections::BTreeMap;
use time::{Duration, OffsetDateTime};
use uuid::Uuid;

/// The server signs with its configured timestamp authority, if any.
#[async_trait::async_trait]
pub trait Sign: Sync {
    async fn sign(
        &self,
        key: &SealIdentity,
        bytes: &mut [u8],
        space: &signxline_seal::Space,
    ) -> Result<(), SealError>;
}

/// Each committed batch leaves the candidate set until its jobs end.
pub async fn rescue(store: &dyn Store) -> Result<()> {
    loop {
        let mut tx = store.begin().await?;
        let batch = tx.completion_candidates(100).await?;
        for &(id, version) in &batch {
            crate::jobs::schedule_completion(&mut *tx, id, version).await?
        }
        tx.commit().await?;
        if batch.len() < 100 {
            return Ok(());
        }
    }
}

pub(crate) struct Input {
    fresh: Fresh,
    head: AuditEventRow,
    sender: User,
    documents: Vec<(BlobMeta, Vec<PageRow>, [u8; 32])>,
    adoptions: Vec<(Uuid, u32, bool, BlobMeta)>,
    views: BTreeMap<String, String>,
}

async fn owner(tx: &mut dyn Tx, id: EnvelopeId) -> Result<Account> {
    let account = tx.envelope_account(id).await?.context("unknown envelope")?;
    tx.get_account(account).await?.context("unknown account")
}

async fn snapshot(tx: &mut dyn Tx, t: &Target<'_>) -> Result<Option<Input>> {
    let (a, v, id) = (t.account().id, t.viewer(), t.envelope_id);
    ensure!(tx.lock_envelope(a, &v, id).await?, "missing envelope");
    let fresh = Fresh::read(tx, t).await?;
    if !fresh.state().all_acted() {
        return Ok(None);
    }
    Ok(Some(inputs(tx, t, fresh).await?))
}

pub(crate) async fn inputs(tx: &mut dyn Tx, t: &Target<'_>, mut fresh: Fresh) -> Result<Input> {
    let (a, v, id) = (t.account().id, t.viewer(), t.envelope_id);
    let sender = tx
        .get_user(fresh.envelope.sender_user_id)
        .await?
        .context("missing sender")?;
    let events = tx.audit_events(a, &v, id).await?;
    crate::audit::check_chain(id, &events)?;
    let mut views = BTreeMap::new();
    for event in &events {
        let record = &event.record;
        if record.action == "view_created"
            && let Some(r) = record.details.get("recipient_id")
            // Whoever has acted can still open a view to read. It says nothing
            // about how they were identified when they acted.
            && !fresh.recipients.iter().any(|row| {
                row.recipient_id.to_string() == *r
                    && row.completed_at.is_some_and(|done| record.at > done)
            })
        {
            let said = record
                .details
                .iter()
                .filter(|(k, _)| *k != "recipient_id")
                .map(|(k, v)| format!("{k} = {v}"))
                .collect::<Vec<_>>()
                .join(", ");
            views.insert(r.clone(), said);
        }
    }
    let head = events
        .into_iter()
        .next_back()
        .context("empty audit chain")?;
    fresh.tabs = tx.tabs(a, &v, id, &Default::default()).await?;
    fresh.tabs.retain(|tab| {
        fresh
            .recipients
            .iter()
            .any(|r| r.recipient_id == tab.recipient_id && r.completed_at.is_some())
    });
    ensure!(
        fresh.tabs.iter().all(|tab| {
            tab.tab_type == TabKind::Tab(TabType::RadioGroup)
                || fresh
                    .documents
                    .iter()
                    .any(|d| Some(d.document_id) == tab.document_id)
        }),
        "tab without a document"
    );
    let prep = tx.document_preps(a, &v, id).await?;
    ensure!(!fresh.documents.is_empty(), "no documents");
    let mut documents = Vec::new();
    for d in &fresh.documents {
        let blob = prep
            .iter()
            .find(|p| p.document_id == d.document_id)
            .and_then(|p| p.working_blob_id)
            .unwrap_or(d.blob_id);
        let meta = tx
            .get_blob_meta(a, blob)
            .await?
            .context("missing working copy")?;
        let pages = tx.pages(a, &v, id, d.document_id).await?;
        ensure!(
            fresh.envelope.status == EnvelopeStatus::Created || !pages.is_empty(),
            "document {} has no pages",
            d.document_id
        );
        let original = if let Some(s) = &d.source {
            tx.get_blob_meta(a, s.blob_id)
                .await?
                .context("missing original")?
                .sha256
        } else {
            d.sha256
        };
        documents.push((meta, pages, original));
    }
    let mut adoptions = Vec::new();
    for r in &fresh.recipients {
        let at = RecipientAt {
            account: a,
            envelope: id,
            recipient: r.recipient_id,
            guid: r.recipient_id_guid,
            auth_version: r.auth_version,
        };
        for image in tx.adopted_signatures(&at).await? {
            if fresh.tabs.iter().any(|tab| {
                tab.recipient_id == r.recipient_id
                    && matches!(
                        tab.tab_type,
                        TabKind::Tab(TabType::SignHere | TabType::InitialHere)
                    )
                    && tab.value == image.id.to_string()
            }) {
                let meta = tx
                    .get_blob_meta(a, image.blob)
                    .await?
                    .context("missing signature")?;
                ensure!(meta.sha256 == image.sha256, "signature changed");
                adoptions.push((image.id, r.recipient_id, image.initials, meta));
            }
        }
    }
    Ok(Input {
        fresh,
        head,
        sender,
        documents,
        adoptions,
        views,
    })
}

/// A fresh snapshot on a race. Keep the objects once commit has been attempted:
/// a lost reply is indistinguishable from a rollback.
pub async fn complete(
    state: &ApiState,
    id: EnvelopeId,
    keys: &Keys,
    fonts: &Fonts,
    sign: &dyn Sign,
) -> Result<()> {
    loop {
        let mut tx = state.store.begin().await?;
        let writer = Writer::system(owner(&mut *tx, id).await?);
        let mut t = Target::new(state, &writer, id, None);
        let input = snapshot(&mut *tx, &t).await?;
        tx.rollback().await?;
        let Some(input) = input else { return Ok(()) };
        t.stamp();
        t.now = t.now.max(input.head.record.at);
        let key = keys.current(t.account().id).await?;
        let mut blobs = Vec::new();
        let result = async {
            let projected = signxline_core::completion::project(&input.fresh.state(), t.now)
                .context("cannot project completion")?;
            let completed = event(&t, &input.head, "completed", BTreeMap::new())?;
            let build = Build {
                stamp: input.fresh.prep.envelope_id_stamping,
                t: &t,
                key: &key,
                sign,
                fonts,
                hash: completed.hash,
            };
            let files = build.files(&input, &projected, &mut blobs).await?;
            let mut tx = state.store.begin().await?;
            let (a, v) = (t.account().id, t.viewer());
            ensure!(tx.lock_envelope(a, &v, id).await?, "missing envelope");
            let row = tx
                .get_envelope(a, id, &v)
                .await?
                .context("missing envelope")?;
            if row.version != input.fresh.envelope.version
                || tx.last_audit_event(a, &v, id).await?.as_ref() != Some(&input.head)
            {
                tx.rollback().await?;
                return Ok(None);
            }
            ensure!(
                keys.still_good(&mut *tx, &key).await?,
                "seal key expired or revoked"
            );
            let change = Change::new(
                apply(&input.fresh.state(), &Action::Finalize, t.now)
                    .map_err(|_| anyhow::anyhow!("cannot finalize"))?,
                (),
            );
            ensure!(
                change.state == projected,
                "completion differs from projection"
            );
            let after = change.envelope(&row, t.now);
            ensure!(
                tx.update_envelope_if_version(a, &v, &after, row.version)
                    .await?,
                "lost envelope"
            );
            for r in recipients(&input.fresh, &change.state)? {
                ensure!(tx.update_recipient(a, &v, id, &r).await?, "lost recipient");
            }
            for meta in &blobs {
                tx.insert_blob_meta(meta).await?
            }
            tx.insert_sealed_files(&files).await?;
            let sealed = event(&t, &completed, "files_sealed", hashes(&files))?;
            for e in [&completed, &sealed] {
                ensure!(tx.append_audit_event(a, &v, e).await?, "audit write failed")
            }
            queue(&mut *tx, &t, &input).await?;
            crate::connect::enqueue(
                &mut *tx,
                &t,
                row.sender_user_id,
                &net_events(&input.fresh.state(), &change.state),
            )
            .await?;
            Ok::<_, anyhow::Error>(Some(tx))
        }
        .await;
        if let Ok(Some(tx)) = result {
            return Ok(tx.commit().await?);
        }
        crate::intake::discard(&state.blobs, &blobs).await;
        result?;
    }
}

fn recipients(f: &Fresh, state: &EnvelopeState) -> Result<Vec<RecipientRow>> {
    f.recipients
        .iter()
        .map(|r| {
            Ok(routed(
                r,
                state
                    .recipients
                    .iter()
                    .find(|s| s.recipient_id == r.recipient_id)
                    .context("lost recipient")?,
            ))
        })
        .collect()
}

fn event(
    t: &Target<'_>,
    prev: &AuditEventRow,
    action: &'static str,
    details: BTreeMap<String, String>,
) -> Result<AuditEventRow> {
    audit_rows(
        t,
        Some((prev.record.clone(), prev.hash)),
        vec![(audit_effect(action, details), EnvelopeStatus::Completed)],
    )?
    .pop()
    .context("missing event")
}

fn hex(hash: &[u8; 32]) -> String {
    hash.iter().map(|b| format!("{b:02x}")).collect()
}

fn hashes(files: &[SealedFile]) -> BTreeMap<String, String> {
    files
        .iter()
        .map(|f| {
            let name = match f.kind {
                SealedKind::Document => format!("document_{}", f.document),
                SealedKind::Combined => "combined".into(),
                SealedKind::CombinedCertificate => "combined_certificate".into(),
                SealedKind::Certificate => "certificate".into(),
            };
            (name, hex(&f.sha256))
        })
        .collect()
}

/// Check the full chain, its link to the completion hash in the PDFs,
/// and every file against the event that immediately follows completion.
pub async fn verify(store: &dyn Store, blobs: &Blobs, id: EnvelopeId) -> Result<()> {
    let mut tx = store.begin().await?;
    let account = owner(&mut *tx, id).await?;
    let viewer = Writer::system(account.clone()).viewer();
    let events = tx.audit_events(account.id, &viewer, id).await?;
    crate::audit::check_chain(id, &events)?;
    let files = tx.sealed_files(id).await?;
    let docs = tx.documents(account.id, &viewer, id).await?;
    let sealed = events
        .windows(2)
        .find(|pair| {
            pair[0].record.action == "completed"
                && pair[0].record.envelope_status == EnvelopeStatus::Completed
                && pair[1].record.action == "files_sealed"
        })
        .context("missing completion events")?;
    let expected = hashes(&files);
    ensure!(
        !docs.is_empty()
            && docs
                .iter()
                .all(|d| expected.contains_key(&format!("document_{}", d.document_id)))
            && expected.contains_key("certificate")
            && expected.contains_key("combined_certificate")
            && (docs.len() == 1 || expected.contains_key("combined"))
            && expected.len() == docs.len() + if docs.len() == 1 { 2 } else { 3 }
            && expected.len() == files.len()
            && sealed[1].record.details == expected,
        "sealed file list differs"
    );
    let mut metas = Vec::new();
    for f in &files {
        metas.push(
            tx.get_blob_meta(account.id, f.blob)
                .await?
                .context("missing file")?,
        )
    }
    tx.rollback().await?;
    let audit_hash = hex(&sealed[0].hash);
    for (f, m) in files.iter().zip(metas) {
        let bytes = blobs.get(&account, &m).await?;
        let (size, sha256, audit_hash) = (f.size, f.sha256, audit_hash.clone());
        ensure!(
            cpu(move || bytes.len() as u64 == size
                && Sha256::digest(&bytes)[..] == sha256
                && memchr::memmem::find(&bytes, audit_hash.as_bytes()).is_some())
            .await?,
            "sealed file changed"
        );
    }
    Ok(())
}

/// Recreate a mail's token on retry without storing a bearer secret in the
/// job, mail or link table. The mail UUID is freshly generated for each target.
pub fn download_token(ring: &KeyRing, account: &Account, id: Uuid) -> Result<String> {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &ring.account_key(&account.wrapped_key)?);
    Ok(URL_SAFE_NO_PAD
        .encode(hmac::sign(&key, format!("signxline/download/{id}").as_bytes()).as_ref()))
}

async fn queue(tx: &mut dyn Tx, t: &Target<'_>, input: &Input) -> Result<()> {
    let sender = (
        MailTarget::Sender(t.envelope_id),
        DownloadTarget::Sender {
            user: input.sender.id,
            address: input.sender.email.clone(),
        },
    );
    let recipients = input
        .fresh
        .recipients
        .iter()
        .filter(|r| r.client_user_id.is_none())
        .map(|r| {
            (
                MailTarget::Recipient(r.recipient_id_guid),
                DownloadTarget::Recipient {
                    guid: r.recipient_id_guid,
                    version: r.link_version,
                },
            )
        });
    for (to, target) in std::iter::once(sender).chain(recipients) {
        let id = Uuid::new_v4();
        let token = download_token(&t.state.oauth.keyring, t.account(), id)?;
        tx.insert_download_link(&DownloadLink {
            hash: random::hash(&token),
            envelope: t.envelope_id,
            target,
            created_at: t.now,
            expires_at: t.now + Duration::days(90),
        })
        .await?;
        tx.insert_mail(&MailRow {
            id,
            to,
            kind: MailKind::Completed,
            status: MailStatus::Queued,
        })
        .await?;
        tx.enqueue_job(NewJob {
            kind: DELIVER_MAIL_KIND.into(),
            payload: serde_json::json!({"mail":id}),
            max_attempts: DELIVER_MAIL_MAX_ATTEMPTS,
            ..Default::default()
        })
        .await?;
    }
    Ok(())
}

struct Build<'a> {
    stamp: bool,
    t: &'a Target<'a>,
    key: &'a SealIdentity,
    sign: &'a dyn Sign,
    fonts: &'a Fonts,
    hash: [u8; 32],
}

fn times(entries: &[(&str, Option<OffsetDateTime>)]) -> Vec<String> {
    entries
        .iter()
        .filter_map(|(name, at)| at.map(|at| format!("{name} {}", cert::timestamp(at))))
        .collect()
}

type Images = BTreeMap<(u32, Uuid), Vec<u8>>;

async fn prepare(
    t: &Target<'_>,
    input: &Input,
    projected: &EnvelopeState,
    hash: [u8; 32],
    fonts: &Fonts,
) -> Result<(cert::Facts, Vec<Part>)> {
    let f = &input.fresh;
    let e = &f.envelope;
    let mut facts = cert::Facts {
        envelope_id: e.id.to_string(),
        subject: e.email_subject.clone(),
        sender: format!("{} <{}>", input.sender.name, input.sender.email),
        account: t.account().name.clone(),
        status: projected.status.as_str().into(),
        completed: projected.status == EnvelopeStatus::Completed,
        issued_at: t.now,
        times: times(&[
            ("Created", Some(e.created_at)),
            ("Sent", e.sent_at),
            ("Delivered", e.delivered_at),
            ("Completed", projected.status_times.completed),
        ]),
        audit_hash: hash,
        documents: vec![],
        recipients: vec![],
    };
    let mut images = Images::new();
    for (id, r, _, meta) in &input.adoptions {
        images.insert((*r, *id), t.state.blobs.get(t.account(), meta).await?);
    }
    let images = std::sync::Arc::new(images);
    let tabs = std::sync::Arc::new(f.tabs.clone());
    for r in recipients(f, projected)? {
        let mut identification = vec![if r.client_user_id.is_some() {
            cert::Identification::Application(
                input
                    .views
                    .get(&r.recipient_id.to_string())
                    .cloned()
                    .unwrap_or_default(),
            )
        } else {
            cert::Identification::EmailLink
        }];
        if r.access_code_hash.is_some() {
            identification.push(cert::Identification::AccessCode)
        }
        let mut signature = None;
        if let Some((id, recipient, _, _)) = input
            .adoptions
            .iter()
            .find(|(_, recipient, initials, _)| *recipient == r.recipient_id && !initials)
        {
            let source = images.clone();
            let key = (*recipient, *id);
            let (width, height, rgba) = cpu(move || signxline_pdf::signature_pixels(&source[&key]))
                .await?
                .context("invalid signature")?;
            signature = Some(cert::Signature {
                width,
                height,
                rgba,
            });
        }
        facts.recipients.push(cert::Recipient {
            name: r.name,
            email: r.email,
            role: r.kind.as_str().into(),
            identification,
            addresses: [r.delivery_ip, r.signing_ip]
                .into_iter()
                .flatten()
                .collect(),
            browser: r.user_agent.unwrap_or_default(),
            disclosure: r.disclosure.map(|d| d.to_string()).unwrap_or_default(),
            times: times(&[
                ("Sent", r.sent_at),
                ("Delivered", r.delivered_at),
                ("Completed", r.completed_at),
            ]),
            signature,
        });
    }
    let mut parts = vec![];

    for (d, (meta, pages, original)) in f.documents.iter().zip(&input.documents) {
        let result = async {
            let source = t.state.blobs.get(t.account(), meta).await?;
            let flat = working_copy(t, source).await?;
            if flat.claim_removed {
                tracing::info!(document = d.document_id, "removed PDF conformance claim")
            }
            let items = {
                let (tabs, images, fonts, pages, id) = (
                    tabs.clone(),
                    images.clone(),
                    fonts.clone(),
                    pages.clone(),
                    d.document_id,
                );
                cpu(move || layout_values(&tabs, id, &pages, &images, &fonts)).await??
            };
            let count = if pages.is_empty() {
                use crate::render::{Call, RenderKind, RenderRequest, Reply, Slot};
                let output = t
                    .state
                    .renderer
                    .run(RenderRequest {
                        kind: RenderKind::Pages,
                        slot: Slot::Image,
                        document: flat.bytes.clone().into(),
                        page_sizes: None,
                        calls: vec![Call::Open],
                        window_budget: None,
                    })
                    .await
                    .map_err(|e| anyhow::anyhow!("open: {e:?}"))?;
                let [Reply::Pages(rows)] = output.replies.as_slice() else {
                    anyhow::bail!("missing draft pages")
                };
                rows.len()
            } else {
                pages.len()
            };
            parts.push(Part::Document {
                source: flat.bytes,
                items,
            });
            facts.documents.push(cert::DocumentFacts {
                name: d.name.clone(),
                pages: count.try_into()?,
                original: *original,
                sealed: None,
                omitted: flat.attachments_removed,
            });

            Ok::<_, anyhow::Error>(())
        }
        .await;
        result.with_context(|| format!("document {}", d.document_id))?;
    }
    Ok((facts, parts))
}

fn preview_fonts(configured: Option<&Fonts>) -> Result<&Fonts> {
    configured.context("missing preview fonts")
}
async fn cpu<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Result<T> {
    Ok(tokio::task::spawn_blocking(work).await?)
}

async fn with_fonts(parts: Vec<Part>, source: &Fonts) -> Result<(Vec<Part>, Vec<Vec<u8>>)> {
    let source = source.clone();
    cpu(move || {
        let fonts = file_fonts(&parts, &source);
        (parts, fonts)
    })
    .await
}

fn file_fonts(parts: &[Part], source: &Fonts) -> Vec<Vec<u8>> {
    let mut fonts = BTreeMap::new();
    for part in parts.iter() {
        if let Part::Document { items, .. } = part {
            for item in items {
                if let Drawn::Text { laid, .. } = item {
                    for font in &laid.fonts {
                        fonts
                            .entry(font.sha256)
                            .or_insert_with(|| source.bytes(font).to_vec());
                    }
                }
            }
        }
    }
    fonts.into_values().collect()
}

async fn certificate(facts: cert::Facts, fonts: &Fonts) -> Result<Vec<u8>> {
    let fonts = fonts.clone();
    Ok(cpu(move || cert::render(&facts, &fonts)).await??)
}

pub(crate) async fn unsealed(
    t: &Target<'_>,
    input: Input,
    kind: Option<SealedKind>,
    in_progress: bool,
) -> Result<Vec<Vec<u8>>> {
    let fonts = preview_fonts(t.state.fonts.as_ref())?;
    let (mut facts, mut parts) =
        prepare(t, &input, &input.fresh.state(), input.head.hash, fonts).await?;
    // A preview is unsigned even when a legacy envelope has completed.
    facts.completed = false;
    let make = async |parts: Vec<Part>| {
        let (parts, fonts) = with_fonts(parts, fonts).await?;
        let job = FileJob {
            in_progress,
            fonts,
            parts,
            meta: Meta {
                envelope_id: t.envelope_id.to_string(),
                audit_hash: None,
                stamp: input.fresh.prep.envelope_id_stamping,
            },
            at: t.now,
            space: 0,
        };
        t.state
            .renderer
            .make_file(&job)
            .await
            .map(|p| p.0)
            .map_err(|e| anyhow::anyhow!("download: {e:?}"))
    };
    if kind == Some(SealedKind::Combined) {
        return Ok(vec![make(parts).await?]);
    }
    let certificate = certificate(facts, fonts).await?;
    match kind {
        Some(SealedKind::Certificate) => Ok(vec![certificate]),
        Some(SealedKind::CombinedCertificate) => {
            parts.push(Part::Certificate(certificate));
            Ok(vec![make(parts).await?])
        }
        None => {
            let mut files = vec![];
            for part in parts {
                files.push(make(vec![part]).await?)
            }
            files.push(certificate);
            Ok(files)
        }
        _ => anyhow::bail!("unexpected collection"),
    }
}

impl Build<'_> {
    async fn files(
        &self,
        input: &Input,
        projected: &EnvelopeState,
        blobs: &mut Vec<BlobMeta>,
    ) -> Result<Vec<SealedFile>> {
        let (mut facts, prepared) =
            prepare(self.t, input, projected, self.hash, self.fonts).await?;
        let mut files = vec![];
        let mut parts = Vec::with_capacity(prepared.len());
        for ((doc, fact), part) in input
            .fresh
            .documents
            .iter()
            .zip(&mut facts.documents)
            .zip(prepared)
        {
            let mut single = vec![part];
            let file = self
                .store(&mut single, SealedKind::Document, doc.document_id, blobs)
                .await
                .with_context(|| format!("document {}", doc.document_id))?;
            parts.append(&mut single);
            fact.sealed = Some(file.sha256);
            files.push(file);
        }
        let mut certificate = vec![Part::Certificate(certificate(facts, self.fonts).await?)];
        files.push(
            self.store(&mut certificate, SealedKind::Certificate, 0, blobs)
                .await?,
        );
        if parts.len() > 1 {
            files.push(
                self.store(&mut parts, SealedKind::Combined, 0, blobs)
                    .await?,
            )
        }
        parts.append(&mut certificate);
        files.push(
            self.store(&mut parts, SealedKind::CombinedCertificate, 0, blobs)
                .await?,
        );
        Ok(files)
    }

    async fn store(
        &self,
        parts: &mut Vec<Part>,
        kind: SealedKind,
        document: u32,
        blobs: &mut Vec<BlobMeta>,
    ) -> Result<SealedFile> {
        const MAX: usize = 128 * 1024;
        let envelope = self.t.envelope_id;
        // Reuse these same unsealed parts for the combined files.
        let (prepared, fonts) = with_fonts(std::mem::take(parts), self.fonts).await?;
        let mut job = FileJob {
            in_progress: false,
            fonts,
            parts: prepared,
            meta: Meta {
                envelope_id: envelope.to_string(),
                audit_hash: Some(self.hash),
                stamp: self.stamp,
            },
            at: self.t.now,
            space: 16 * 1024 + self.key.chain().iter().map(Vec::len).sum::<usize>(),
        };
        ensure!(job.space <= MAX, "seal chain too long");
        let renderer = &self.t.state.renderer;
        loop {
            let (mut bytes, made) = renderer
                .make_file(&job)
                .await
                .map_err(|e| anyhow::anyhow!("make {kind:?}: {e:?}"))?;
            let verified = renderer
                .verify_file(&job, &bytes)
                .await
                .map_err(|e| anyhow::anyhow!("verify {kind:?}: {e:?}"))?;
            ensure!(made == verified, "signature spaces differ");
            let space = signxline_seal::Space {
                contents: verified.contents,
                byte_range: verified.byte_range,
            };
            match self.sign.sign(self.key, &mut bytes, &space).await {
                Err(SealError::TooSmall { .. }) if job.space < MAX => {
                    job.space = (2 * job.space).min(MAX);
                    continue;
                }
                result => result?,
            }
            let meta = self
                .t
                .state
                .blobs
                .put(self.t.account(), "application/pdf", &bytes)
                .await?;
            let file = SealedFile {
                envelope,
                kind,
                document,
                blob: meta.id,
                size: meta.size,
                sha256: meta.sha256,
            };
            *parts = job.parts;
            blobs.push(meta);
            return Ok(file);
        }
    }
}

// Task 12 moves this to send. Today's working copies have not been flattened.
async fn working_copy(t: &Target<'_>, source: Vec<u8>) -> Result<signxline_pdf::Flattened> {
    t.state
        .renderer
        .flatten(&source)
        .await
        .map_err(|e| anyhow::anyhow!("flatten: {e:?}"))
}

// Task 12 stores the areas and laid lines at finish.
fn layout_values(
    tabs: &[TabRow],
    document: u32,
    pages: &[PageRow],
    images: &Images,
    fonts: &Fonts,
) -> Result<Vec<Drawn>> {
    let mut items = vec![];
    for tab in tabs.iter().filter(|t| t.document_id == Some(document)) {
        if tab.tab_type == TabKind::Tab(TabType::RadioGroup) {
            continue;
        }
        let p = tab.position.as_ref().context("unplaced tab")?;
        let page = p.page;
        let bounds = pages
            .iter()
            .find(|b| b.page == page)
            .context("unknown page")?;
        let font_size = tab
            .props
            .font_size
            .map_or(DEFAULT_FONT_POINTS, |s| s.points()) as f32;
        let area = layout::area(
            &TabBox {
                x: p.x as f32,
                y: p.y as f32,
                width: Some(p.width as f32),
                height: Some(p.height as f32),
                font_size,
            },
            &[],
            (bounds.width as f32, bounds.height as f32),
        );
        let on = tab.props.selected.unwrap_or(false);
        items.push(match tab.tab_type {
            TabKind::Radio => Drawn::Radio { page, area, on },
            TabKind::Tab(TabType::Checkbox) => Drawn::Check { page, area, on },
            TabKind::Tab(TabType::SignHere | TabType::InitialHere) => {
                if tab.value.is_empty()
                    && (tab.props.optional == Some(true) || tab.required == Some(false))
                {
                    continue;
                }
                let png = images
                    .get(&(tab.recipient_id, tab.value.parse()?))
                    .context("missing adopted signature")?
                    .clone();
                Drawn::Image { page, area, png }
            }
            _ => {
                let text = if tab.tab_type == TabKind::Tab(TabType::List) {
                    tab.props
                        .list_items
                        .iter()
                        .find(|i| i.selected)
                        .or_else(|| {
                            tab.props
                                .list_items
                                .iter()
                                .find(|i| !tab.value.is_empty() && i.value == tab.value)
                        })
                        .map(|i| i.text.as_str())
                        .or_else(|| tab.value.is_empty().then_some(""))
                        .context("unknown list item")?
                } else {
                    &tab.value
                };
                if text.is_empty() {
                    continue;
                }
                let chain = fonts.chain(
                    tab.props.font.as_deref().unwrap_or("Arial"),
                    tab.props.bold.unwrap_or(false),
                );
                let laid = layout::lay_out(text, &chain, font_size, area, fonts)
                    .map_err(|_| anyhow::anyhow!("value does not fit"))?;
                Drawn::Text { page, area, laid }
            }
        });
    }
    Ok(items)
}

#[test]
fn download_shares_configured_fonts() {
    let fonts = Fonts::load(Some(std::path::Path::new(
        "../signxline-fonts/tests/fixtures",
    )))
    .unwrap();
    let preview = preview_fonts(Some(&fonts)).unwrap();
    assert_eq!(
        fonts.chain("Arial", false).len(),
        preview.chain("Arial", false).len()
    );
}
#[tokio::test]
async fn download_cpu_runs_off_runtime() {
    assert_ne!(
        std::thread::current().id(),
        cpu(|| std::thread::current().id()).await.unwrap()
    );
}
