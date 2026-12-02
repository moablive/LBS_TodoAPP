//! Transcrição de áudio do Telegram (Whisper via Groq) e download do arquivo.

use anyhow::{Context, Result, bail};
use reqwest::multipart::{Form, Part};
use serde_json::Value;

pub async fn transcrever_audio(http: &reqwest::Client, groq_key: Option<&str>, audio: Vec<u8>) -> Result<String> {
    let Some(key) = groq_key else {
        bail!("GROQ_API_KEY is not set");
    };

    let arquivo = Part::bytes(audio)
        .file_name("audio.ogg")
        .mime_str("audio/ogg")
        .context("mime do áudio")?;
    let form = Form::new()
        .part("file", arquivo)
        .text("model", "whisper-large-v3-turbo")
        .text("language", "pt");

    let resp = http
        .post("https://api.groq.com/openai/v1/audio/transcriptions")
        .bearer_auth(key)
        .multipart(form)
        .send()
        .await
        .context("chamando a Groq")?;

    if !resp.status().is_success() {
        let status = resp.status();
        let corpo = resp.text().await.unwrap_or_default();
        tracing::error!("Groq API Error: {corpo}");
        bail!("Groq API error: {status}");
    }
    let data: Value = resp.json().await.context("resposta da Groq")?;
    Ok(data["text"].as_str().unwrap_or_default().to_string())
}

/// Baixa o arquivo do Telegram a partir do `file_path` devolvido por `getFile`.
pub async fn baixar_arquivo(http: &reqwest::Client, token: &str, file_path: &str) -> Result<Vec<u8>> {
    let url = format!("https://api.telegram.org/file/bot{token}/{file_path}");
    let resp = http.get(url).send().await.context("baixando o áudio")?;
    if !resp.status().is_success() {
        bail!("Telegram file error: {}", resp.status());
    }
    Ok(resp.bytes().await.context("lendo o áudio")?.to_vec())
}
