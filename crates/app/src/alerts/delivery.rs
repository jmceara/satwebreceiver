// SPDX-License-Identifier: GPL-3.0-or-later

//! The delivery of the alerts through the external channels (task 318, ADR-039 decisions 5 to 7).
//! Each channel has a low-priority thread with its own bounded queue on the alert bus: a slow or
//! dead server delays only that thread, and a full queue loses its oldest records, which are
//! counted. A message is tried a limited number of times; the final failure is shown in the
//! status of the channel and published, so that a rule on `alert.delivery_failed` can raise it.
//!
//! Alerts only inform: nothing here is waited for by the evaluation. The settings are read from
//! the configuration at each attempt and the secret from the credential store, never kept.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, TryLockError};
use std::time::{Duration, SystemTime};

use rustls::pki_types::CertificateDer;
use swr_alert::delivery::{
    Channel, ChannelStatus, DeliveryError, EmailMessage, NtfyMessage, Outcome, Retry,
    email_message, email_test_message, ntfy_message, ntfy_test_message, ntfy_topic_url,
    telegram_body, telegram_retry_after, telegram_test_text, telegram_text, webhook_body,
    webhook_test_body,
};
use swr_alert::{AlertEvent, AlertSource};
use swr_api::{AlertDelivery, TestRefused};
use swr_auth::{AuthError, SecretStore};
use swr_config::{
    ConfigManager, EmailChannel, InterfaceLanguage, NtfyChannel, TelegramChannel, WebhookChannel,
};
use swr_core::{
    DegradationState, EventBus, Priority, Sensitive, StopToken, Subscription, Treatment,
};

use crate::outbound::{Post, TextPost, post_json, post_json_reading, post_text};
use crate::smtp::{self, Mail};

/// Records waiting for a channel.
pub const DELIVERY_QUEUE: usize = 64;
/// The deadline of one request (as ADR-030).
const DEADLINE: Duration = Duration::from_secs(20);
/// The wait of an idle channel between two looks at its queue.
const IDLE: Duration = Duration::from_millis(500);
/// The host of the Bot API of Telegram: the only destination of the channel.
const TELEGRAM_API: &str = "https://api.telegram.org";
/// The longest wait asked for by Telegram that is honoured; a longer one ends the delivery at the
/// next attempt like any other failure.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(300);
/// The pause between two messages while the station is under high load.
const REDUCED_PAUSE: Duration = Duration::from_secs(5);
/// The same under critical load.
const MINIMAL_PAUSE: Duration = Duration::from_secs(15);

/// What a channel did.
#[derive(Debug, Default)]
struct Progress {
    queued: AtomicU64,
    delivered: AtomicU64,
    failed: AtomicU64,
    dropped: AtomicU64,
    last: Mutex<Option<Outcome>>,
    /// Held while a test runs.
    testing: Mutex<()>,
    /// The wait the server asked for after the last refusal.
    retry_after: Mutex<Option<Duration>>,
}

struct Shared {
    configuration: Arc<ConfigManager>,
    secrets: SecretStore,
    retry: Retry,
    load: DegradationState,
    failures: EventBus<Channel>,
    webhook: Progress,
    telegram: Progress,
    ntfy: Progress,
    email: Progress,
    /// Another host for the Bot API, set by the code of a test, never by the settings.
    telegram_api: OnceLock<String>,
    /// One more root certificate for the SMTP server, set by the code of a test, never by the
    /// settings.
    smtp_root: OnceLock<CertificateDer<'static>>,
}

/// A message ready for its channel: the text and what the channel adds to it.
struct Message {
    body: String,
    ntfy: Option<NtfyMessage>,
    email: Option<EmailMessage>,
}

impl From<String> for Message {
    fn from(body: String) -> Self {
        Self {
            body,
            ntfy: None,
            email: None,
        }
    }
}

impl From<NtfyMessage> for Message {
    fn from(message: NtfyMessage) -> Self {
        Self {
            body: message.text.clone(),
            ntfy: Some(message),
            email: None,
        }
    }
}

impl From<EmailMessage> for Message {
    fn from(message: EmailMessage) -> Self {
        Self {
            body: String::new(),
            ntfy: None,
            email: Some(message),
        }
    }
}

/// The channels of the station; a clone is the same ones.
#[derive(Clone)]
pub struct Delivery(Arc<Shared>);

impl Delivery {
    pub(super) fn new(
        configuration: Arc<ConfigManager>,
        secrets: SecretStore,
        retry: Retry,
        load: DegradationState,
    ) -> Self {
        Self(Arc::new(Shared {
            configuration,
            secrets,
            retry,
            load,
            failures: EventBus::new(),
            webhook: Progress::default(),
            telegram: Progress::default(),
            ntfy: Progress::default(),
            email: Progress::default(),
            telegram_api: OnceLock::new(),
            smtp_root: OnceLock::new(),
        }))
    }

    /// The channels whose delivery failed for good, one event for each lost message.
    pub(super) fn failures(&self) -> &EventBus<Channel> {
        &self.0.failures
    }

    /// Sends the Telegram messages to `base` (a test double on this computer) instead of the Bot
    /// API. Not reachable from the settings or the API.
    #[allow(dead_code)] // Used by the tests of the application only.
    pub fn use_telegram_api(&self, base: &str) {
        let _ = self
            .0
            .telegram_api
            .set(base.trim_end_matches('/').to_owned());
    }

    /// Accepts the certificate of a stand-in SMTP server on this computer. Not reachable from the
    /// settings or the API.
    #[allow(dead_code)] // Used by the tests of the application only.
    pub fn trust_smtp_certificate(&self, certificate: CertificateDer<'static>) {
        let _ = self.0.smtp_root.set(certificate);
    }

    fn email(&self) -> EmailChannel {
        let snapshot = self.0.configuration.snapshot();
        snapshot.settings().alerts.channels.email.clone()
    }

    fn telegram(&self) -> TelegramChannel {
        let snapshot = self.0.configuration.snapshot();
        snapshot.settings().alerts.channels.telegram.clone()
    }

    fn ntfy(&self) -> NtfyChannel {
        let snapshot = self.0.configuration.snapshot();
        snapshot.settings().alerts.channels.ntfy.clone()
    }

    fn language(&self) -> InterfaceLanguage {
        let snapshot = self.0.configuration.snapshot();
        snapshot.settings().interface.language
    }

    fn progress(&self, channel: Channel) -> &Progress {
        match channel {
            Channel::Webhook => &self.0.webhook,
            Channel::Telegram => &self.0.telegram,
            Channel::Ntfy => &self.0.ntfy,
            Channel::Email => &self.0.email,
        }
    }

    /// The messages delivered, given up and lost to a full queue, in every channel.
    pub(super) fn totals(&self) -> [u64; 3] {
        Channel::ALL.iter().fold([0; 3], |sum, channel| {
            let p = self.progress(*channel);
            [&p.delivered, &p.failed, &p.dropped]
                .map(|n| n.load(Ordering::Relaxed))
                .iter()
                .zip(sum)
                .map(|(n, before)| n + before)
                .collect::<Vec<_>>()
                .try_into()
                .unwrap_or(sum)
        })
    }

    fn webhook(&self) -> WebhookChannel {
        let snapshot = self.0.configuration.snapshot();
        snapshot.settings().alerts.channels.webhook.clone()
    }

    /// Whether the channel is on and gets the record, by the settings now.
    fn wants(&self, channel: Channel, event: &AlertEvent) -> bool {
        match channel {
            Channel::Webhook => {
                let settings = self.webhook();
                settings.enabled && channel.takes(settings.minimum_severity, &event.record)
            }
            Channel::Email => {
                let settings = self.email();
                settings.enabled && channel.takes(settings.minimum_severity, &event.record)
            }
            Channel::Ntfy => {
                let settings = self.ntfy();
                settings.enabled && channel.takes(settings.minimum_severity, &event.record)
            }
            Channel::Telegram => {
                let settings = self.telegram();
                settings.enabled && channel.takes(settings.minimum_severity, &event.record)
            }
        }
    }

    /// One attempt, with the settings now.
    fn send(&self, channel: Channel, message: &Message) -> Result<(), DeliveryError> {
        let Message { body, ntfy, email } = message;
        match channel {
            Channel::Email => self.send_email(email.as_ref().ok_or(DeliveryError::Failed)?),
            Channel::Ntfy => {
                let settings = self.ntfy();
                let (Some(server), Some(topic), Some(message)) = (
                    settings.url.as_deref(),
                    settings.topic.as_deref(),
                    ntfy.as_ref(),
                ) else {
                    return Err(DeliveryError::NotConfigured);
                };
                // The token is optional (a public topic); it travels as a bearer credential.
                let bearer = self
                    .0
                    .secrets
                    .get(channel.secret_name())
                    .map_err(|_| DeliveryError::SecretUnavailable)?
                    .map(|token| Sensitive::new(format!("Bearer {}", token.expose())));
                let url = Sensitive::new(ntfy_topic_url(server, topic));
                post_text(&TextPost {
                    url: url.expose(),
                    secret: bearer.as_ref().map(|value| ("Authorization", value)),
                    headers: &[
                        ("X-Title", message.title),
                        ("X-Priority", message.priority),
                        ("X-Tags", message.tags),
                    ],
                    text: body,
                    allow_private: settings.allow_private,
                    timeout: DEADLINE,
                })
            }
            Channel::Webhook => {
                let settings = self.webhook();
                let url = settings
                    .url
                    .as_deref()
                    .ok_or(DeliveryError::NotConfigured)?;
                let secret = self
                    .0
                    .secrets
                    .get(channel.secret_name())
                    .map_err(|_| DeliveryError::SecretUnavailable)?;
                post_json(&Post {
                    url,
                    secret: secret.as_ref().map(|s| (settings.header_name.as_str(), s)),
                    json: body,
                    allow_private: settings.allow_private,
                    timeout: DEADLINE,
                })
            }
            Channel::Telegram => {
                let settings = self.telegram();
                let chat = settings
                    .chat_id
                    .as_deref()
                    .ok_or(DeliveryError::NotConfigured)?;
                let token = self
                    .0
                    .secrets
                    .get(channel.secret_name())
                    .map_err(|_| DeliveryError::SecretUnavailable)?
                    .ok_or(DeliveryError::NotConfigured)?;
                let base = self
                    .0
                    .telegram_api
                    .get()
                    .map_or(TELEGRAM_API, String::as_str);
                // The token is part of the path: the address is never logged or returned.
                let url = Sensitive::new(format!("{base}/bot{}/sendMessage", token.expose()));
                let json = telegram_body(chat, body);
                let result = post_json_reading(&Post {
                    url: url.expose(),
                    secret: None,
                    json: &json,
                    allow_private: self.0.telegram_api.get().is_some(),
                    timeout: DEADLINE,
                });
                match result {
                    Ok(()) => Ok(()),
                    Err((error, answer)) => {
                        *self
                            .0
                            .telegram
                            .retry_after
                            .lock()
                            .unwrap_or_else(PoisonError::into_inner) = (error.status()
                            == Some(429))
                        .then(|| telegram_retry_after(&answer))
                        .flatten();
                        Err(error)
                    }
                }
            }
        }
    }

    fn send_email(&self, message: &EmailMessage) -> Result<(), DeliveryError> {
        let settings = self.email();
        let (Some(host), Some(from), false) = (
            settings.host.as_deref(),
            settings.from.as_deref(),
            settings.to.is_empty(),
        ) else {
            return Err(DeliveryError::NotConfigured);
        };
        // A user name without its password is a sign-in that would only be refused.
        let password = match settings.username {
            None => None,
            Some(_) => Some(
                self.0
                    .secrets
                    .get(Channel::Email.secret_name())
                    .map_err(|_| DeliveryError::SecretUnavailable)?
                    .ok_or(DeliveryError::NotConfigured)?,
            ),
        };
        smtp::send(&Mail {
            host,
            port: settings.port,
            security: settings.security,
            sign_in: settings.username.as_deref().zip(password.as_ref()),
            from,
            to: &settings.to,
            message,
            allow_private: settings.allow_private,
            extra_root: self.0.smtp_root.get(),
            timeout: DEADLINE,
        })
    }

    fn ended(
        &self,
        channel: Channel,
        attempts: u32,
        test: bool,
        error: Option<DeliveryError>,
    ) -> Outcome {
        let outcome = Outcome {
            at: SystemTime::now(),
            attempts,
            test,
            error,
        };
        let progress = self.progress(channel);
        *progress.last.lock().unwrap_or_else(PoisonError::into_inner) = Some(outcome);
        let code = error.map_or("delivered", DeliveryError::code);
        let status = error.and_then(DeliveryError::status);
        if error.is_none() {
            swr_logging::network!(
                info,
                channel = channel.name(),
                attempts,
                test,
                "alert delivered"
            );
        } else {
            swr_logging::network!(
                warn,
                channel = channel.name(),
                attempts,
                test,
                reason = code,
                status,
                "alert not delivered"
            );
        }
        outcome
    }

    /// Sends one record until it is delivered, fails for good, is no longer wanted or the
    /// application stops.
    fn deliver(&self, channel: Channel, event: &AlertEvent, stop: &StopToken) {
        let message: Message = match channel {
            Channel::Webhook => webhook_body(event).into(),
            Channel::Telegram => telegram_text(event, self.language()).into(),
            Channel::Ntfy => ntfy_message(event, self.language()).into(),
            Channel::Email => email_message(event, self.language()).into(),
        };
        let progress = self.progress(channel);
        let mut attempts = 0;
        while self.wants(channel, event) {
            attempts += 1;
            let Err(error) = self.send(channel, &message) else {
                progress.delivered.fetch_add(1, Ordering::Relaxed);
                self.ended(channel, attempts, false, None);
                return;
            };
            if let Some(wait) = self.0.retry.wait(attempts, error) {
                // A flood-control refusal says how long to wait: never sooner than that.
                let asked = progress
                    .retry_after
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .take()
                    .map_or(Duration::ZERO, |asked| asked.min(MAX_RETRY_AFTER));
                let wait = wait.max(asked);
                if stop.wait_timeout(wait) {
                    return;
                }
                continue;
            }
            progress.failed.fetch_add(1, Ordering::Relaxed);
            self.ended(channel, attempts, false, Some(error));
            // A lost notice about another lost notice raises nothing: two dead channels would
            // otherwise keep reporting each other.
            if event.record.source != AlertSource::AlertDeliveryFailed {
                self.0.failures.publish(channel);
            }
            return;
        }
    }

    fn pause(&self) -> Duration {
        match self.0.load.treatment(Priority::OperationalInformation) {
            Treatment::Full => Duration::ZERO,
            Treatment::Reduced => REDUCED_PAUSE,
            Treatment::Minimal => MINIMAL_PAUSE,
        }
    }

    /// The body of the thread of a channel. Returns after a stop request; what is still queued is
    /// not sent.
    pub(super) fn run(
        &self,
        channel: Channel,
        records: &Subscription<AlertEvent>,
        stop: &StopToken,
    ) {
        let progress = self.progress(channel);
        let count = |records: &Subscription<AlertEvent>| {
            let queued = u64::try_from(records.len()).unwrap_or(u64::MAX);
            progress.queued.store(queued, Ordering::Relaxed);
            progress
                .dropped
                .store(records.dropped_total(), Ordering::Relaxed);
        };
        while !stop.is_stopped() {
            count(records);
            let Some(delivery) = records.try_recv() else {
                let _ = stop.wait_timeout(IDLE);
                continue;
            };
            // A channel that is off empties its queue: what happened then is not sent later.
            if self.wants(channel, &delivery.event) {
                self.deliver(channel, &delivery.event, stop);
                let _ = stop.wait_timeout(self.pause());
            }
        }
        if !records.is_empty() {
            swr_logging::network!(
                info,
                channel = channel.name(),
                records = records.len(),
                "alerts left undelivered at the stop"
            );
        }
    }
}

impl AlertDelivery for Delivery {
    fn status(&self, channel: Channel) -> ChannelStatus {
        let progress = self.progress(channel);
        let (enabled, configured) = match channel {
            Channel::Webhook => {
                let settings = self.webhook();
                (settings.enabled, settings.url.is_some())
            }
            Channel::Telegram => {
                let settings = self.telegram();
                (settings.enabled, settings.chat_id.is_some())
            }
            Channel::Ntfy => {
                let settings = self.ntfy();
                (
                    settings.enabled,
                    settings.url.is_some() && settings.topic.is_some(),
                )
            }
            Channel::Email => {
                let settings = self.email();
                let complete =
                    settings.host.is_some() && settings.from.is_some() && !settings.to.is_empty();
                (settings.enabled, complete)
            }
        };
        ChannelStatus {
            enabled,
            configured,
            secret_set: self.0.secrets.is_set(channel.secret_name()).ok(),
            queued: progress.queued.load(Ordering::Relaxed),
            delivered: progress.delivered.load(Ordering::Relaxed),
            failed: progress.failed.load(Ordering::Relaxed),
            dropped: progress.dropped.load(Ordering::Relaxed),
            last: *progress.last.lock().unwrap_or_else(PoisonError::into_inner),
        }
    }

    fn test(&self, channel: Channel) -> Result<Outcome, TestRefused> {
        if !self.status(channel).configured {
            return Err(TestRefused::NotConfigured);
        }
        let _one = match self.progress(channel).testing.try_lock() {
            Ok(guard) => guard,
            Err(TryLockError::Poisoned(poisoned)) => poisoned.into_inner(),
            Err(TryLockError::WouldBlock) => return Err(TestRefused::Running),
        };
        let message: Message = match channel {
            Channel::Webhook => webhook_test_body(SystemTime::now()).into(),
            Channel::Telegram => telegram_test_text(self.language()).into(),
            Channel::Ntfy => ntfy_test_message(self.language()).into(),
            Channel::Email => email_test_message(self.language(), SystemTime::now()).into(),
        };
        let result = self.send(channel, &message);
        Ok(self.ended(channel, 1, true, result.err()))
    }

    fn set_secret(
        &self,
        channel: Channel,
        secret: Option<Sensitive<String>>,
    ) -> Result<(), AuthError> {
        let name = channel.secret_name();
        match secret {
            Some(secret) => self.0.secrets.set(name, secret),
            None => self.0.secrets.remove(name).map(|_| ()),
        }
    }
}
