//! Authorities, seal keys and revocation lists (Plan 1.6 spec §6.2, §9).

use signxline_core::{SealAuthorityId, SealKeyId, SecretPurpose};

use super::*;
use crate::{RevokedCertificate, SealAuthority, SealCrl, SealKey};

fn at(n: i64) -> OffsetDateTime {
    OffsetDateTime::from_unix_timestamp(1_800_000_000 + n).unwrap()
}

fn sealed() -> SealedSecret {
    KeyRing::new(MasterKey::generate()).seal_secret(SecretPurpose::SealKey, "test", b"plain")
}

fn authority() -> SealAuthority {
    let id = SealAuthorityId::new();
    SealAuthority {
        id,
        certificate: id.0.as_bytes().to_vec(),
        private_key: sealed(),
        not_before: at(0),
        not_after: at(1000),
        replaced_at: None,
        crl_number: 0,
        crl: None,
    }
}

fn key(authority: SealAuthorityId, account: AccountId) -> SealKey {
    let id = SealKeyId::new();
    SealKey {
        id,
        authority,
        account,
        serial: id.0.as_bytes().to_vec(),
        certificate: vec![1, 2, 3],
        private_key: sealed(),
        not_before: at(1),
        not_after: at(999),
        replaced_at: None,
        revoked_at: None,
    }
}

fn list(n: i64) -> SealCrl {
    SealCrl {
        der: vec![n as u8; 4],
        this_update: at(n),
        next_update: at(n + 30),
    }
}

/// A store with an account, an authority and the account's key.
async fn with_key(store: &Arc<dyn Store>) -> (AccountId, SealAuthority, SealKey) {
    migrated(store).await;
    let a = account("A");
    put_account(store, &a).await;
    let authority = authority();
    let key = key(authority.id, a.id);
    let mut tx = store.begin().await.unwrap();
    assert!(tx.insert_seal_authority(&authority).await.unwrap());
    assert!(tx.insert_seal_key(&key).await.unwrap());
    tx.commit().await.unwrap();
    (a.id, authority, key)
}

pub(super) async fn seal_keys_roundtrip(store: Arc<dyn Store>) {
    let (a, authority, k) = with_key(&store).await;
    let mut tx = store.begin().await.unwrap();
    let found = tx.seal_authority_current().await.unwrap().unwrap();
    assert_eq!(found, authority);
    let all = tx.seal_authorities().await.unwrap();
    assert_eq!(all.as_slice(), std::slice::from_ref(&authority));
    let locked = tx.lock_seal_authority(authority.id).await.unwrap();
    assert_eq!(locked.as_ref(), Some(&authority));
    let none = tx.lock_seal_authority(SealAuthorityId::new()).await;
    assert_eq!(none.unwrap(), None);
    assert_eq!(tx.seal_key_current(a).await.unwrap(), Some(k.clone()));
    assert_eq!(tx.seal_key(k.id).await.unwrap(), Some(k.clone()));
    assert_eq!(tx.seal_key(SealKeyId::new()).await.unwrap(), None);
    let in_use = tx.seal_keys_in_use(authority.id).await.unwrap();
    assert_eq!(in_use.as_slice(), std::slice::from_ref(&k));
    let none = tx.seal_key_current(AccountId::new()).await.unwrap();
    assert_eq!(none, None);
    tx.commit().await.unwrap();

    // Saving the account again leaves its key.
    let mut tx = store.begin().await.unwrap();
    let row = tx.get_account(a).await.unwrap().unwrap();
    tx.upsert_account(&row).await.unwrap();
    assert_eq!(tx.seal_key_current(a).await.unwrap(), Some(k.clone()));
    drop(tx);

    let shown = format!("{k:?} {authority:?}");
    for secret in [&k.private_key, &authority.private_key] {
        assert!(!shown.contains(&format!("{:?}", secret.sealed)), "{shown}");
    }
}

pub(super) async fn one_seal_key_in_use(store: Arc<dyn Store>) {
    migrated(&store).await;
    let a = account("A");
    put_account(&store, &a).await;
    let run = |store: Arc<dyn Store>, barrier: Arc<Barrier>| async move {
        let mine = authority();
        barrier.wait().await;
        let mut tx = store.begin().await.unwrap();
        let made = tx.insert_seal_authority(&mine).await.unwrap();
        let current = tx.seal_authority_current().await.unwrap().unwrap().id;
        assert_eq!(made, current == mine.id);
        let mine = key(current, a.id);
        assert_eq!(tx.insert_seal_key(&mine).await.unwrap(), made);
        let in_use = tx.seal_key_current(a.id).await.unwrap().unwrap().id;
        assert_eq!(made, in_use == mine.id);
        tx.commit().await.unwrap();
        made
    };
    let barrier = Arc::new(Barrier::new(2));
    let one = tokio::spawn(run(store.clone(), barrier.clone()));
    let other = tokio::spawn(run(store.clone(), barrier));
    let made = [one.await.unwrap(), other.await.unwrap()];
    assert_ne!(made[0], made[1]);
    let mut tx = store.begin().await.unwrap();
    assert_eq!(tx.seal_authorities().await.unwrap().len(), 1);
}

pub(super) async fn seal_serials_are_unique(store: Arc<dyn Store>) {
    let (_, authority, k) = with_key(&store).await;
    let b = account("B");
    put_account(&store, &b).await;
    let mut tx = store.begin().await.unwrap();
    let twin = SealKey {
        serial: k.serial,
        ..key(authority.id, b.id)
    };
    let result = tx.insert_seal_key(&twin).await;
    assert!(matches!(result, Err(StoreError::Conflict(_))), "{result:?}");
}

pub(super) async fn seal_authority_lock(store: Arc<dyn Store>) {
    let (_, authority, k) = with_key(&store).await;
    let mut tx = store.begin().await.unwrap();
    tx.lock_seal_authority(authority.id).await.unwrap().unwrap();
    let id = authority.id;
    let second = tokio::spawn({
        let store = store.clone();
        async move {
            let mut tx = store.begin().await.unwrap();
            let authority = tx.lock_seal_authority(id).await.unwrap().unwrap();
            let revoked = tx.revoked_seal_certificates(id).await.unwrap();
            (authority, revoked)
        }
    });
    // Time for the second to get past a lock that doesn't hold.
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(!second.is_finished());
    assert!(tx.revoke_seal_key(k.id, at(5)).await.unwrap());
    tx.put_seal_crl(id, 7, &list(5)).await.unwrap();
    tx.commit().await.unwrap();
    let (authority, revoked) = second.await.unwrap();
    assert_eq!(authority.crl_number, 7);
    assert_eq!(authority.crl, Some(list(5)));
    let revoked_at = at(5);
    let serial = k.serial;
    assert_eq!(revoked, [RevokedCertificate { serial, revoked_at }]);
}

pub(super) async fn seal_key_replaced_and_revoked(store: Arc<dyn Store>) {
    let (a, authority, k) = with_key(&store).await;
    let mut tx = store.begin().await.unwrap();
    assert!(tx.replace_seal_key(k.id, at(5)).await.unwrap());
    assert!(!tx.replace_seal_key(k.id, at(6)).await.unwrap());
    let replaced = SealKey {
        replaced_at: Some(at(5)),
        ..k.clone()
    };
    assert_eq!(tx.seal_key_current(a).await.unwrap(), None);
    assert_eq!(tx.seal_keys_in_use(authority.id).await.unwrap(), []);
    assert_eq!(tx.seal_key(k.id).await.unwrap(), Some(replaced.clone()));
    let revoked = tx.revoked_seal_certificates(authority.id).await.unwrap();
    assert_eq!(revoked, []);

    // Revoking the old one leaves the new one in use.
    let new = key(authority.id, a);
    assert!(tx.insert_seal_key(&new).await.unwrap());
    assert!(tx.revoke_seal_key(k.id, at(7)).await.unwrap());
    assert!(!tx.revoke_seal_key(k.id, at(8)).await.unwrap());
    let revoked = SealKey {
        revoked_at: Some(at(7)),
        ..replaced
    };
    assert_eq!(tx.seal_key(k.id).await.unwrap(), Some(revoked));
    assert_eq!(tx.seal_key_current(a).await.unwrap(), Some(new.clone()));

    // One in use is replaced and revoked at once.
    assert!(tx.revoke_seal_key(new.id, at(9)).await.unwrap());
    let revoked = SealKey {
        replaced_at: Some(at(9)),
        revoked_at: Some(at(9)),
        ..new.clone()
    };
    assert_eq!(tx.seal_key(new.id).await.unwrap(), Some(revoked));
    assert_eq!(tx.seal_key_current(a).await.unwrap(), None);
    assert_eq!(tx.seal_keys_in_use(authority.id).await.unwrap(), []);
    let entry = |k: &SealKey, n| RevokedCertificate {
        serial: k.serial.clone(),
        revoked_at: at(n),
    };
    let revoked = tx.revoked_seal_certificates(authority.id).await.unwrap();
    assert_eq!(revoked, [entry(&k, 7), entry(&new, 9)]);
    let mut ids = [k.id, new.id];
    ids.sort_by_key(|id| id.to_string());
    let all = tx.seal_keys(a).await.unwrap();
    assert_eq!(all.iter().map(|k| k.id).collect::<Vec<_>>(), ids);
    assert_eq!(tx.seal_keys(AccountId::new()).await.unwrap(), []);
    assert!(tx.insert_seal_key(&key(authority.id, a)).await.unwrap());
}

pub(super) async fn seal_authority_replaced(store: Arc<dyn Store>) {
    let (a, old, k) = with_key(&store).await;
    let mut tx = store.begin().await.unwrap();
    assert!(!tx.insert_seal_authority(&authority()).await.unwrap());
    assert!(tx.replace_seal_authority(old.id, at(5)).await.unwrap());
    assert!(!tx.replace_seal_authority(old.id, at(6)).await.unwrap());
    assert_eq!(tx.seal_authority_current().await.unwrap(), None);
    let new = SealAuthority {
        not_before: at(5),
        ..authority()
    };
    assert!(tx.insert_seal_authority(&new).await.unwrap());
    let current = tx.seal_authority_current().await.unwrap();
    assert_eq!(current.as_ref(), Some(&new));
    tx.put_seal_crl(old.id, 1, &list(1)).await.unwrap();
    let old = SealAuthority {
        replaced_at: Some(at(5)),
        crl_number: 1,
        crl: Some(list(1)),
        ..old
    };
    assert_eq!(tx.seal_authorities().await.unwrap(), [old, new]);
    // Its keys stay in use.
    assert_eq!(tx.seal_key_current(a).await.unwrap(), Some(k));
}

pub(super) async fn seal_crl_number_only_grows(store: Arc<dyn Store>) {
    let (_, authority, _) = with_key(&store).await;
    let id = authority.id;
    let mut tx = store.begin().await.unwrap();
    tx.put_seal_crl(id, 3, &list(1)).await.unwrap();
    for number in [0, 2, 3] {
        let result = tx.put_seal_crl(id, number, &list(2)).await;
        assert!(matches!(result, Err(StoreError::Conflict(_))), "{number}");
    }
    tx.remove_seal_crl(id).await.unwrap();
    let removed = tx.lock_seal_authority(id).await.unwrap().unwrap();
    assert_eq!((removed.crl_number, removed.crl), (3, None));
    let result = tx.put_seal_crl(id, 3, &list(2)).await;
    assert!(matches!(result, Err(StoreError::Conflict(_))));
    tx.put_seal_crl(id, 4, &list(2)).await.unwrap();
    let made = tx.lock_seal_authority(id).await.unwrap().unwrap();
    assert_eq!((made.crl_number, made.crl), (4, Some(list(2))));
}
