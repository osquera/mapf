//! Sends the links that people sign in with.

use std::{env, time::Duration};

use anyhow::Context;
use lettre::{
    message::{header::ContentType, Mailbox},
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
};

const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone)]
pub enum Mailer {
    Smtp {
        transport: Box<AsyncSmtpTransport<Tokio1Executor>>,
        from: Mailbox,
    },
    /// Writes links to the log, for development
    Log,
}

// Without the password
impl std::fmt::Debug for Mailer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Smtp { from, .. } => write!(f, "SMTP from {from}"),
            Self::Log => write!(f, "Log"),
        }
    }
}

impl Mailer {
    /// None if email hasn't been set up on a public website.
    pub fn from_env(site_url: &str) -> anyhow::Result<Option<Self>> {
        let Some(url) = env::var("SMTP_URL").ok().filter(|url| !url.is_empty()) else {
            let is_local = site_url.starts_with("http://localhost");
            return Ok(is_local.then_some(Self::Log));
        };
        let from = env::var("MAIL_FROM").context("SMTP_URL needs MAIL_FROM too")?;
        Ok(Some(Self::Smtp {
            // Not with the cause, which may contain the password
            transport: Box::new(
                AsyncSmtpTransport::<Tokio1Executor>::from_url(&url)
                    .map_err(|_| anyhow::anyhow!("SMTP_URL is invalid"))?
                    .timeout(Some(TIMEOUT))
                    .build(),
            ),
            from: from.parse().context("MAIL_FROM is invalid")?,
        }))
    }

    pub async fn send_link(&self, to: lettre::Address, link: &str) -> anyhow::Result<()> {
        let Self::Smtp { transport, from } = self else {
            tracing::info!("Sign-in link for {to}: {link}");
            return Ok(());
        };
        let message = Message::builder()
            .from(from.clone())
            .to(Mailbox::new(None, to))
            .subject("Sign in to mapf.dev")
            .header(ContentType::TEXT_PLAIN)
            .body(format!(
                "Open this link to sign in to mapf.dev:\n\n{link}\n\n\
                 It works once, within the next 15 minutes. If you didn't ask for it, you \
                 can ignore this message.\n"
            ))?;
        transport.send(message).await?;
        Ok(())
    }
}
