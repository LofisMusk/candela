//! Outgoing email: SMTP via `lettre`, or the log when SMTP is not configured.

use std::sync::{Arc, Mutex};

use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor,
    message::{Mailbox, header::ContentType},
    transport::smtp::authentication::Credentials,
};

use crate::config::{SmtpConfig, SmtpTls};

/// A plain-text email.
#[derive(Debug, Clone)]
pub struct Email {
    pub to: String,
    pub subject: String,
    pub body: String,
}

/// Where emails go.
#[derive(Clone)]
pub enum Mailer {
    Smtp {
        transport: Box<AsyncSmtpTransport<Tokio1Executor>>,
        from: Mailbox,
    },
    /// Development mode: the whole email is written to the log at info level.
    Log,
    /// Collects emails in memory. Used by integration tests.
    Capture(Arc<Mutex<Vec<Email>>>),
}

impl Mailer {
    pub fn from_config(smtp: Option<&SmtpConfig>) -> anyhow::Result<Self> {
        let Some(smtp) = smtp else {
            tracing::warn!("SMTP_HOST is not set: emails will be written to the log");
            return Ok(Self::Log);
        };
        let mut builder = match smtp.tls {
            SmtpTls::StartTls => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&smtp.host)?,
            SmtpTls::Tls => AsyncSmtpTransport::<Tokio1Executor>::relay(&smtp.host)?,
            SmtpTls::None => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&smtp.host),
        }
        .port(smtp.port);
        if let (Some(user), Some(password)) = (&smtp.user, &smtp.password) {
            builder = builder.credentials(Credentials::new(user.clone(), password.clone()));
        }
        Ok(Self::Smtp {
            transport: Box::new(builder.build()),
            from: smtp.from.parse()?,
        })
    }

    /// Sends `email` in a background task, so response times do not reveal whether
    /// an email was sent (account enumeration) and slow SMTP does not block requests.
    pub fn send_in_background(&self, email: Email) {
        let mailer = self.clone();
        tokio::spawn(async move {
            if let Err(err) = mailer.send(&email).await {
                tracing::error!(error = %format!("{err:#}"), subject = %email.subject, "failed to send email");
            }
        });
    }

    pub async fn send(&self, email: &Email) -> anyhow::Result<()> {
        match self {
            Self::Smtp { transport, from } => {
                let message = Message::builder()
                    .from(from.clone())
                    .to(email.to.parse()?)
                    .subject(&email.subject)
                    .header(ContentType::TEXT_PLAIN)
                    .body(email.body.clone())?;
                transport.send(message).await?;
                tracing::info!(subject = %email.subject, "email sent");
            }
            Self::Log => {
                tracing::info!(
                    to = %email.to,
                    subject = %email.subject,
                    "SMTP not configured, email not sent:\n{}",
                    email.body
                );
            }
            Self::Capture(sink) => {
                if let Ok(mut sink) = sink.lock() {
                    sink.push(email.clone());
                }
            }
        }
        Ok(())
    }
}
