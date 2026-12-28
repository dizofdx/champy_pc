use prost::Message;
use reqwest::header::{CONTENT_TYPE, TE};
use std::time::Duration;

#[derive(Clone, PartialEq, Message)]
pub struct QueryStatsRequest {
    #[prost(string, tag = "1")]
    pub pattern: String,
    #[prost(bool, tag = "2")]
    pub reset: bool,
}

#[derive(Clone, PartialEq, Message)]
pub struct Stat {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(int64, tag = "2")]
    pub value: i64,
}

#[derive(Clone, PartialEq, Message)]
pub struct QueryStatsResponse {
    #[prost(message, repeated, tag = "1")]
    pub stat: Vec<Stat>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TrafficCounters {
    pub uplink_bytes: u64,
    pub downlink_bytes: u64,
}

/// Zero-spawn gRPC-over-HTTP/2 loopback client for Xray `StatsService/QueryStats`.
/// Avoids `protoc` and avoids spawning `xray.exe api statsquery` every 2.5 seconds.
#[derive(Clone)]
pub struct XrayStatsClient {
    http: reqwest::Client,
}

impl XrayStatsClient {
    pub fn new() -> Result<Self, reqwest::Error> {
        let http = reqwest::Client::builder()
            .http2_prior_knowledge()
            .no_proxy()
            .timeout(Duration::from_millis(1_500))
            .build()?;
        Ok(Self { http })
    }

    pub async fn query_outbound_traffic(
        &self,
        api_port: u16,
        outbound_tag_prefix: &str,
    ) -> Result<TrafficCounters, String> {
        let req = QueryStatsRequest {
            pattern: format!("outbound>>>{outbound_tag_prefix}"),
            reset: false,
        };
        let encoded = req.encode_to_vec();
        let mut frame = Vec::with_capacity(5 + encoded.len());
        frame.push(0); // uncompressed gRPC frame
        frame.extend_from_slice(&(encoded.len() as u32).to_be_bytes());
        frame.extend_from_slice(&encoded);

        let url = format!(
            "http://127.0.0.1:{api_port}/xray.app.stats.command.StatsService/QueryStats"
        );
        let resp = self
            .http
            .post(url)
            .header(CONTENT_TYPE, "application/grpc")
            .header(TE, "trailers")
            .body(frame)
            .send()
            .await
            .map_err(|e| format!("StatsService request failed: {e}"))?;

        if !resp.status().is_success() {
            return Err(format!("StatsService HTTP {}", resp.status()));
        }
        let body = resp
            .bytes()
            .await
            .map_err(|e| format!("StatsService body error: {e}"))?;
        if body.len() < 5 {
            return Ok(TrafficCounters::default());
        }
        let msg_len = u32::from_be_bytes([body[1], body[2], body[3], body[4]]) as usize;
        if body.len() < 5 + msg_len {
            return Err("StatsService truncated gRPC frame".to_string());
        }
        let decoded = QueryStatsResponse::decode(&body[5..5 + msg_len])
            .map_err(|e| format!("StatsService decode error: {e}"))?;

        let mut counters = TrafficCounters::default();
        for s in decoded.stat {
            let val = s.value.max(0) as u64;
            if s.name.ends_with(">>>traffic>>>uplink") {
                counters.uplink_bytes = counters.uplink_bytes.saturating_add(val);
            } else if s.name.ends_with(">>>traffic>>>downlink") {
                counters.downlink_bytes = counters.downlink_bytes.saturating_add(val);
            }
        }
        Ok(counters)
    }
}

/// Converts monotonic counter deltas into instantaneous bytes/sec rates.
#[derive(Debug, Default)]
pub struct SpeedTracker {
    last: Option<(TrafficCounters, i64)>,
}

impl SpeedTracker {
    pub fn reset(&mut self) {
        self.last = None;
    }

    pub fn update(&mut self, current: TrafficCounters, now_ms: i64) -> (u64, u64) {
        let (down_bps, up_bps, _, _) = self.update_with_delta(current, now_ms);
        (down_bps, up_bps)
    }

    pub fn update_with_delta(&mut self, current: TrafficCounters, now_ms: i64) -> (u64, u64, u64, u64) {
        let Some((prev, prev_ms)) = self.last else {
            self.last = Some((current, now_ms));
            return (0, 0, 0, 0);
        };
        let dt_ms = now_ms.saturating_sub(prev_ms);
        self.last = Some((current, now_ms));
        if dt_ms <= 0 {
            return (0, 0, 0, 0);
        }
        let d_down = current.downlink_bytes.saturating_sub(prev.downlink_bytes);
        let d_up = current.uplink_bytes.saturating_sub(prev.uplink_bytes);
        let down_bps = (d_down as u128 * 1000 / dt_ms as u128) as u64;
        let up_bps = (d_up as u128 * 1000 / dt_ms as u128) as u64;
        (down_bps, up_bps, d_down, d_up)
    }
}
