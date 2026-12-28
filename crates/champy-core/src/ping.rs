use crate::model::{BACKUP_TEST_URL, DEFAULT_TEST_URL};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::Semaphore;

pub async fn measure_delay_via_http_proxy(
    proxy_port: u16,
    test_url: &str,
    timeout: Duration,
) -> Option<i64> {
    let target = if test_url.trim().is_empty() {
        DEFAULT_TEST_URL
    } else {
        test_url.trim()
    };
    let proxy = reqwest::Proxy::all(format!("http://127.0.0.1:{proxy_port}")).ok()?;
    let client = reqwest::Client::builder()
        .proxy(proxy)
        .timeout(timeout)
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .ok()?;

    match probe_once(&client, target).await {
        Ok(ms) => Some(ms),
        Err(retryable) if retryable && target == DEFAULT_TEST_URL => {
            probe_once(&client, BACKUP_TEST_URL).await.ok()
        }
        Err(_) => None,
    }
}

async fn probe_once(client: &reqwest::Client, url: &str) -> Result<i64, bool> {
    let started = Instant::now();
    let resp = client.get(url).send().await.map_err(|e| {
        let msg = e.to_string().to_ascii_lowercase();
        e.is_timeout()
            || e.is_connect()
            || msg.contains("timeout")
            || msg.contains("connection reset")
            || msg.contains("unreachable")
    })?;
    let status = resp.status().as_u16();
    if status == 204 || (200..400).contains(&status) {
        Ok(started.elapsed().as_millis().max(1) as i64)
    } else {
        Err(false)
    }
}

/// Runs bounded concurrent latency probes (`Semaphore(concurrency)`) matching champy `#DIR`.
pub async fn run_bounded_probes<F>(
    items: Vec<(String, u16)>,
    test_url: String,
    concurrency: usize,
    timeout: Duration,
    mut on_result: F,
) where
    F: FnMut(String, Option<i64>) + Send,
{
    let sem = Arc::new(Semaphore::new(concurrency.max(1)));
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    for (id, port) in items {
        let sem = sem.clone();
        let tx = tx.clone();
        let url = test_url.clone();
        tokio::spawn(async move {
            let Ok(_permit) = sem.acquire_owned().await else {
                return;
            };
            let ms = measure_delay_via_http_proxy(port, &url, timeout).await;
            let _ = tx.send((id, ms));
        });
    }
    drop(tx);
    while let Some((id, ms)) = rx.recv().await {
        on_result(id, ms);
    }
}
