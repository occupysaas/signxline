//! A queued nonce by itself cannot be used to accept an invitation.
use crate::text::{Message, f, t};
use aws_lc_rs::hmac;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use signxline_core::{KeyRing, Secret};
pub fn token(keys: &KeyRing, nonce: &str) -> Secret {
    let key = hmac::Key::new(hmac::HMAC_SHA256, &keys.derive_key("account-invitation"));
    Secret(URL_SAFE_NO_PAD.encode(hmac::sign(&key, nonce.as_bytes()).as_ref()))
}

use crate::{
    OAuthState, csrf,
    limits::{Kind, peer_key},
    pages::{self, PageError, escape},
    password, random,
    session::CookieKind,
};
use axum::{
    extract::{ConnectInfo, Form, FromRequest, Request, State},
    http::{HeaderMap, header},
    response::Response,
};
use serde_json::{Value, json};
use signxline_core::{UserId, password_rules::PasswordRules};
use signxline_store::{AccountChange, Invitation, StoreError, User, UserStatus};
use std::{net::SocketAddr, sync::Arc};

pub(crate) const SCRIPT: &str = "if(location.hash){document.getElementById('link').value=location.hash.slice(1);history.replaceState(null,'',location.pathname);document.forms[0].requestSubmit()}";

fn limit(state: &OAuthState, peer: SocketAddr) -> Result<(), PageError> {
    state
        .limiter
        .check(
            Kind::ActivationIp,
            &peer_key(peer),
            state.limits.login_per_minute,
            state.clock.now(),
        )
        .map_err(PageError::TooManyAttempts)
}

pub(crate) async fn start(
    State(state): State<Arc<OAuthState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Response, PageError> {
    limit(&state, peer)?;
    let cookie = CookieKind::Activation
        .read(&headers, state.dev_http)
        .filter(|c| c.expose().len() == 43)
        .unwrap_or_else(random::token);
    let csrf = csrf::token(&state.keyring, cookie.expose());
    let mut page = pages::invitation(
        &format!(
            r#"<h1>{}</h1>
<form method="post" action="/oauth/activate">
<input type="hidden" name="csrf" value="{}">
<label for="link">{}</label>
<input id="link" name="link" type="password" autocomplete="off" required autofocus>
<button type="submit">{}</button></form><script>{SCRIPT}</script>"#,
            t("invite.review"),
            csrf.expose(),
            t("invite.paste"),
            t("login.continue")
        ),
        Some(SCRIPT),
    );
    page.headers_mut().insert(
        header::SET_COOKIE,
        CookieKind::Activation
            .set(state.dev_http, &cookie)
            .map_err(|_| PageError::ServerError)?,
    );
    Ok(page)
}

#[derive(serde::Deserialize)]
struct Input {
    csrf: String,
    link: String,
    #[serde(default)]
    accept: bool,
    #[serde(default)]
    password: String,
    #[serde(default)]
    code: String,
}
pub(crate) async fn submit(
    State(state): State<Arc<OAuthState>>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    req: Request,
) -> Result<Response, PageError> {
    limit(&state, peer)?;
    let headers = req.headers().clone();
    let restart = || note("invite.expired");
    let Some(cookie) = CookieKind::Activation.read(&headers, state.dev_http) else {
        return Ok(restart());
    };
    let Form(mut input) = Form::<Input>::from_request(req, &())
        .await
        .map_err(|_| PageError::Forbidden)?;
    input.link = input
        .link
        .trim()
        .rsplit('#')
        .next()
        .unwrap_or_default()
        .into();
    let binding = format!("accept:{}:{}", cookie.expose(), input.link);
    if !csrf::verify(
        &state.keyring,
        if input.accept {
            &binding
        } else {
            cookie.expose()
        },
        &input.csrf,
    ) {
        return Ok(restart());
    }
    input.csrf = csrf::token(&state.keyring, &binding).expose().into();
    accept(&state, &headers, input)
        .await
        .map_err(|e| pages::server_error("activate", &e))
}

fn note(text: &str) -> Response {
    pages::invitation(
        &format!("<h1>{}</h1><p>{}</p>", t("invite.title"), t(text)),
        None,
    )
}
fn expired() -> Response {
    note("invite.invalid")
}

impl Input {
    fn review(
        &self,
        invite: &Invitation,
        account: &str,
        password: bool,
        provider: Option<&crate::oidc::Offer>,
        error: Option<(&str, Message<'_>)>,
    ) -> Response {
        let mut main = format!(
            r#"<h1>{}</h1><p>{}</p>
<form method="post" action="/oauth/activate">
<input type="hidden" name="csrf" value="{}">
<input type="hidden" name="link" value="{}">
<input type="hidden" name="accept" value="true">"#,
            f("invite.join", &[("name", account)]),
            f("invite.for", &[("email", &invite.email)]),
            escape(&self.csrf),
            escape(&self.link)
        );
        if let Some((_, message)) = error {
            main.push_str(&format!(
                r#"<p id="error" role="alert" class="alert">{}</p>"#,
                message.html()
            ))
        }
        let focus = error.map_or(
            if invite.access.is_some() {
                "code"
            } else {
                "password"
            },
            |e| e.0,
        );
        let mut field = |id: &str, label: &str, autocomplete: &str| {
            let invalid = if error.is_some_and(|e| e.0 == id) {
                r#"aria-invalid="true" aria-describedby="error""#
            } else {
                ""
            };
            let autofocus = if focus == id { "autofocus" } else { "" };
            main.push_str(&format!(r#"<label for="{id}">{}</label><input type="password" id="{id}" name="{id}" autocomplete="{autocomplete}" required {invalid} {autofocus}>"#,t(label)));
        };
        if invite.access.is_some() {
            field("code", "invite.code", "off")
        }
        if password {
            field("password", "password.choose", "new-password")
        }
        main.push_str(&format!(
            r#"<button type="submit">{}</button></form>"#,
            t("invite.accept")
        ));
        if password && let Some(p) = provider {
            main.push_str(&sign_in_link(p, true, false));
        }
        pages::invitation(&main, None)
    }
}

fn rules(settings: &Value) -> Option<PasswordRules> {
    if settings == &json!({}) {
        return Some(PasswordRules::BASIC);
    }
    if settings["version"] != 1 {
        return None;
    }
    let Some(p) = settings.get("password") else {
        return Some(PasswordRules::BASIC);
    };
    if p == &json!({}) {
        return Some(PasswordRules::BASIC);
    }
    match p["passwordStrengthType"].as_str()? {
        "basic" => Some(PasswordRules::BASIC),
        "medium" => Some(PasswordRules::MEDIUM),
        "strong" => Some(PasswordRules::STRONG),
        "custom" => Some(PasswordRules {
            min: p["minimumPasswordLength"]
                .as_u64()
                .filter(|n| (6..=15).contains(n))? as u32,
            upper: p["passwordIncludeUpperCase"].as_bool()?,
            lower: p["passwordIncludeLowerCase"].as_bool()?,
            digit: p["passwordIncludeDigit"].as_bool()?,
            special: p["passwordIncludeSpecialCharacter"].as_bool()?,
            digit_or_special: p["passwordIncludeDigitOrSpecialCharacter"].as_bool()?,
        }),
        _ => None,
    }
}

fn sign_in_link(p: &crate::oidc::Offer, alternative: bool, switch: bool) -> String {
    let query = p.console_query(switch);
    let key = if alternative {
        "invite.instead"
    } else {
        "login.provider"
    };
    format!(
        r#"<p><a class="provider" href="/console/login{query}" target="_blank" rel="noopener noreferrer">{}</a></p><p>{}</p>"#,
        f(key, &[("name", &p.name)]),
        t("invite.reopen")
    )
}

async fn needs_password(
    tx: &mut dyn signxline_store::Tx,
    provider: Option<&crate::oidc::Offer>,
    user: Option<&User>,
) -> Result<bool, StoreError> {
    if user.is_some_and(|u| u.password_hash.is_some()) {
        return Ok(false);
    }
    if let Some(p) = provider {
        if !p.passwords {
            return Ok(false);
        }
        if let Some(u) = user
            && tx
                .identities_of(u.id)
                .await?
                .iter()
                .any(|i| i.issuer == p.issuer)
        {
            return Ok(false);
        }
    }
    Ok(true)
}

async fn accept(
    state: &OAuthState,
    headers: &HeaderMap,
    input: Input,
) -> Result<Response, StoreError> {
    let hash = random::hash(&input.link);
    let mut read = state.store.begin().await?;
    let Some(candidate) = read
        .invitation(hash)
        .await?
        .filter(|r| r.expires > state.clock.now())
    else {
        return Ok(expired());
    };
    let account = candidate.account;
    let existing = read.find_user_by_email(&candidate.email).await?;
    let provider = crate::oidc::offer_for(state, &mut *read, &candidate.email).await?;
    let provider = provider.as_ref();
    let prepare_password = needs_password(&mut *read, provider, existing.as_ref()).await?;
    read.rollback().await?;
    let password = Secret(input.password.clone());
    let mut encoded = None;
    let mut correct = true;
    if input.accept {
        if let Some(access) = candidate.access {
            let code = input.code.to_lowercase();
            correct =
                tokio::task::spawn_blocking(move || password::verify_password(&access, &code))
                    .await
                    .unwrap_or(false);
        }
        if correct && prepare_password && password.expose().len() <= crate::MAX_PASSWORD_LEN {
            let secret = password.clone();
            encoded = Some(
                tokio::task::spawn_blocking(move || password::hash_password(&secret))
                    .await
                    .ok()
                    .and_then(Result::ok)
                    .ok_or_else(|| StoreError::Db("password hashing failed".into()))?,
            );
        }
    }
    let mut retried = false;
    loop {
        let mut tx = state.store.begin().await?;
        let lock = tx.change_rights(account).await?;
        if tx
            .suspension(account)
            .await?
            .is_some_and(|s| s.level == signxline_store::SuspensionLevel::All)
        {
            return Ok(note("error.account"));
        }
        let Some(invite) = tx.use_invitation(&lock, hash, state.clock.now()).await? else {
            return Ok(expired());
        };
        let Some(target) = tx.get_account(account).await? else {
            return Ok(expired());
        };
        // It may have changed since the preflight read.
        let provider = crate::oidc::offer_for(state, &mut *tx, &invite.email).await?;
        let provider = provider.as_ref();
        let found = tx.find_user_by_email(&invite.email).await?;
        let new_user = found.is_none();
        if let Some(u) = &found {
            tx.lock_seed_user(u.id).await?;
        }
        let login = match CookieKind::Session.read(headers, state.dev_http) {
            Some(cookie) => {
                // Never lock a second user for a mismatched session.
                let binding = random::hash(cookie.expose());
                match tx.get_login_session(binding, state.clock.now()).await? {
                    Some(l) if found.as_ref().is_some_and(|u| u.id == l.user_id) => {
                        tx.hold_console_login(binding, state.clock.now()).await?
                    }
                    other => other,
                }
            }
            None => None,
        };
        if let Some(p) = provider
            && login
                .as_ref()
                .is_some_and(|l| found.as_ref().is_none_or(|u| u.id != l.user_id))
        {
            return Ok(pages::invitation(
                &format!(
                    "<h1>{}</h1><p>{}</p>{}",
                    t("invite.wrong"),
                    f("invite.switch", &[("email", &invite.email)]),
                    sign_in_link(p, false, true)
                ),
                None,
            ));
        }
        let mut user = match found {
            Some(found) => {
                if login.as_ref().is_some_and(|l| l.user_id != found.id) {
                    return Ok(note("invite.signOut"));
                }
                let Some(current) = tx
                    .find_user_by_email(&invite.email)
                    .await?
                    .filter(|u| u.id == found.id)
                else {
                    return Ok(expired());
                };
                current
            }
            None if login.is_some() => {
                return Ok(note("invite.other"));
            }
            None => User {
                id: UserId::new(),
                email: invite.email.clone(),
                name: invite.name.clone(),
                status: UserStatus::Active,
                password_hash: None,
                created_at: state.clock.now(),
            },
        };
        if user.status != UserStatus::Active {
            return Ok(note("error.account"));
        }
        // The preflight read only decided whether to prepare a hash.
        // Recheck the issuer after locking the invited user.
        let set_password = needs_password(&mut *tx, provider, (!new_user).then_some(&user)).await?;
        if !set_password || tx.get_totp(user.id).await?.is_some() {
            let authorized = match &login {
                Some(l) => {
                    l.user_id == user.id && (l.totp_passed || tx.get_totp(user.id).await?.is_none())
                }
                None => false,
            };
            if !authorized {
                if let Some(p) = provider {
                    return Ok(pages::invitation(
                        &format!(
                            "<h1>{}</h1><p>{}</p>{}",
                            f("invite.join", &[("name", &target.name)]),
                            f("invite.as", &[("email", &invite.email)]),
                            sign_in_link(p, false, false)
                        ),
                        None,
                    ));
                }
                return Ok(pages::invitation(
                    &format!(
                        r#"<h1>{}</h1><p>{}</p>
<a href="/console/login" target="_blank" rel="noopener">{}</a>
<form method="post" action="/oauth/activate"><input type="hidden" name="link" value="{}"><input type="hidden" name="csrf" value="{}"><button type="submit">{}</button></form>"#,
                        f("invite.signIn", &[("name", &target.name)]),
                        f("invite.tab", &[("email", &invite.email)]),
                        t("login.submit"),
                        escape(&input.link),
                        csrf::token(
                            &state.keyring,
                            CookieKind::Activation
                                .read(headers, state.dev_http)
                                .unwrap()
                                .expose()
                        )
                        .expose(),
                        t("invite.continue")
                    ),
                    None,
                ));
            }
        }
        if !input.accept || set_password != prepare_password {
            return Ok(input.review(&invite, &target.name, set_password, provider, None));
        }
        if !correct {
            tx.wrong_code(&lock, &invite.id).await?;
            let ended = tx.invitation(hash).await?.is_none();
            tx.commit().await?;
            if ended {
                return Ok(expired());
            }
            return Ok(input.review(
                &invite,
                &target.name,
                set_password,
                provider,
                Some(("code", Message::Key("invite.check"))),
            ));
        }
        if set_password {
            let Some(encoded) = encoded.clone() else {
                return Ok(input.review(
                    &invite,
                    &target.name,
                    true,
                    provider,
                    Some(("password", Message::Key("password.long"))),
                ));
            };
            let mut settings = vec![target.settings];
            for m in tx.memberships_for_user(user.id).await? {
                settings.push(
                    tx.get_account(m.account_id)
                        .await?
                        .ok_or_else(|| StoreError::Db("missing account".into()))?
                        .settings,
                );
            }
            for value in settings {
                let rule =
                    rules(&value).ok_or_else(|| StoreError::Db("invalid password rules".into()))?;
                if let Err(why) = rule.check(&password) {
                    return Ok(input.review(
                        &invite,
                        &target.name,
                        true,
                        provider,
                        Some(("password", Message::Password(why))),
                    ));
                }
            }
            user.password_hash = Some(encoded);
            if new_user {
                if !tx.insert_invited_user(&lock, &user).await? {
                    // A different account may have just established this password.
                    tx.rollback().await?;
                    if !retried {
                        retried = true;
                        continue;
                    }
                    return Ok(note("invite.again"));
                }
            } else {
                tx.upsert_user(&user).await?;
            }
        }
        if tx
            .membership_accounts_any_status(user.id)
            .await?
            .contains(&account)
        {
            return Ok(expired());
        }
        let at = state.clock.now();
        tx.activate_member(&lock, &invite.id, user.id, at).await?;
        tx.audit_directory(&lock,&[AccountChange{account_id:account,at,actor:Some((user.id,user.name)),client_ip:None,action:"user.accept".into(),details:json!({"invitationId":invite.id,"userId":user.id,"old":"ActivationSent","new":"Active"})}]).await?;
        let now = state.clock.now();
        if invite.expires <= now || login.is_some_and(|l| l.expires_at <= now) {
            return Ok(expired());
        }
        tx.commit().await?;
        return Ok(note("invite.joined"));
    }
}
