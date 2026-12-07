use std::{net::Ipv4Addr, sync::Arc};

use base64::{Engine, engine::general_purpose::STANDARD};
use futures_util::{SinkExt, StreamExt};
use rustls::{
    ClientConfig, DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{ring, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use tokio::net::TcpStream;
use tokio_tungstenite::{
    Connector, MaybeTlsStream, WebSocketStream, connect_async_tls_with_config,
    tungstenite::{Message, client::IntoClientRequest, http::header::AUTHORIZATION},
};

use crate::{LcuCredentials, LcuError, Result};

const TOPICS: [&str; 2] = [
    "OnJsonApiEvent_lol-champ-select_v1_session",
    "OnJsonApiEvent_lol-gameflow_v1_gameflow-phase",
];

#[derive(Debug)]
struct LoopbackVerifier;

impl ServerCertVerifier for LoopbackVerifier {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        name: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> std::result::Result<ServerCertVerified, rustls::Error> {
        if name == &ServerName::from(Ipv4Addr::LOCALHOST) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General("expected LCU loopback".into()))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            signature,
            &ring::default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        signature: &DigitallySignedStruct,
    ) -> std::result::Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            signature,
            &ring::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        ring::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

pub struct Subscription(WebSocketStream<MaybeTlsStream<TcpStream>>);

impl Subscription {
    pub async fn connect(credentials: &LcuCredentials) -> Result<Self> {
        let mut request = format!("wss://127.0.0.1:{}/", credentials.port())
            .into_client_request()
            .map_err(|_| LcuError::ClientSetup)?;
        let encoded = STANDARD.encode(format!("riot:{}", credentials.token().as_str()));
        let mut auth = tokio_tungstenite::tungstenite::http::HeaderValue::from_str(&format!(
            "Basic {encoded}"
        ))
        .map_err(|_| LcuError::ClientSetup)?;
        auth.set_sensitive(true);
        request.headers_mut().insert(AUTHORIZATION, auth);

        let config = ClientConfig::builder_with_provider(Arc::new(ring::default_provider()))
            .with_safe_default_protocol_versions()
            .map_err(|_| LcuError::ClientSetup)?
            .dangerous()
            .with_custom_certificate_verifier(Arc::new(LoopbackVerifier))
            .with_no_client_auth();
        let (mut socket, _) = connect_async_tls_with_config(
            request,
            None,
            true,
            Some(Connector::Rustls(Arc::new(config))),
        )
        .await
        .map_err(|_| LcuError::SessionUnavailable)?;
        for topic in TOPICS {
            socket
                .send(Message::text(format!(r#"[5,"{topic}"]"#)))
                .await
                .map_err(|_| LcuError::SessionUnavailable)?;
        }
        Ok(Self(socket))
    }

    pub async fn next_change(&mut self) -> Result<()> {
        while let Some(Ok(message)) = self.0.next().await {
            match message {
                Message::Text(text) if is_change(&text) => return Ok(()),
                // Ping은 tungstenite가 Pong으로 자동 응답(프로토콜 제어 프레임, LCU 요청 아님).
                Message::Close(_) => break,
                _ => {}
            }
        }
        Err(LcuError::SessionUnavailable)
    }
}

fn is_change(text: &str) -> bool {
    type Event<'a> = (u8, &'a str, &'a serde_json::value::RawValue);
    matches!(serde_json::from_str::<Event>(text), Ok((8, topic, payload))
        if TOPICS.contains(&topic) && payload.get().starts_with('{'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_both_subscriptions() {
        for topic in TOPICS {
            assert!(is_change(&format!(r#"[8,"{topic}",{{"data":null}}]"#)));
        }
    }

    #[test]
    fn ignores_unrelated_and_malformed_messages() {
        for text in [r#"[8,"OnJsonApiEvent",{}]"#, "[", ""] {
            assert!(!is_change(text));
        }
        let topic = TOPICS[0];
        for text in [
            format!(r#"[5,"{topic}",{{}}]"#),
            format!(r#"[8,"{topic}",null]"#),
        ] {
            assert!(!is_change(&text));
        }
    }
}
