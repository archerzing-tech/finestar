#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamRoute {
    ListModels,
    GetModel,
    ChatCompletions,
    Responses,
    Messages,
}

impl UpstreamRoute {
    pub fn is_inference(self) -> bool {
        matches!(
            self,
            UpstreamRoute::ChatCompletions | UpstreamRoute::Responses | UpstreamRoute::Messages
        )
    }
}

fn valid_model_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | ':'))
}

pub fn match_route(method: &str, raw_path: &str) -> Option<UpstreamRoute> {
    if raw_path.len() > 256 || !raw_path.starts_with('/') {
        return None;
    }
    let path = raw_path.split('?').next().unwrap_or(raw_path);
    if path.contains("//")
        || path.contains('\\')
        || path.contains('%')
        || path.contains("..")
        || path.ends_with('/')
        || path.chars().any(|c| c.is_control())
    {
        return None;
    }
    let path = path.to_ascii_lowercase();
    match (method, path.as_str()) {
        ("GET", "/v1/models") => Some(UpstreamRoute::ListModels),
        ("POST", "/v1/chat/completions") => Some(UpstreamRoute::ChatCompletions),
        ("POST", "/v1/responses") => Some(UpstreamRoute::Responses),
        ("POST", "/v1/messages") => Some(UpstreamRoute::Messages),
        ("GET", p) if p.starts_with("/v1/models/") => {
            let id = &p["/v1/models/".len()..];
            if valid_model_id(id) {
                Some(UpstreamRoute::GetModel)
            } else {
                None
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allows_only_whitelisted_routes() {
        assert_eq!(match_route("GET", "/v1/models"), Some(UpstreamRoute::ListModels));
        assert_eq!(match_route("GET", "/v1/models/qwen3.8-flash-next"), Some(UpstreamRoute::GetModel));
        assert_eq!(match_route("POST", "/v1/chat/completions"), Some(UpstreamRoute::ChatCompletions));
        assert_eq!(match_route("POST", "/v1/responses"), Some(UpstreamRoute::Responses));
        assert_eq!(match_route("POST", "/v1/messages"), Some(UpstreamRoute::Messages));
    }

    #[test]
    fn blocks_admin_and_monitoring_paths() {
        for (m, p) in [
            ("GET", "/health"),
            ("GET", "/metrics"),
            ("GET", "/slots"),
            ("GET", "/settings"),
            ("POST", "/unload"),
            ("POST", "/v1/load"),
            ("GET", "/api/requests"),
            ("GET", "/v1/status"),
            ("GET", "/v1/vram"),
            ("POST", "/v1/embeddings"),
            ("POST", "/v1/chat/completions/extra"),
        ] {
            assert_eq!(match_route(m, p), None, "{m} {p} should be blocked");
        }
    }

    #[test]
    fn blocks_traversal_and_encoding_tricks() {
        for (m, p) in [
            ("GET", "/v1/models/..%2f..%2fsettings"),
            ("GET", "/v1/models/../settings"),
            ("GET", "/v1//models"),
            ("GET", "/v1/models/"),
            ("GET", "/v1/models/a/b"),
            ("PUT", "/v1/chat/completions"),
            ("GET", "/v1/chat/completions"),
            ("POST", "/v1/models"),
        ] {
            assert_eq!(match_route(m, p), None, "{m} {p} should be blocked");
        }
    }

    #[test]
    fn allows_query_string_on_valid_route() {
        assert_eq!(
            match_route("GET", "/v1/models?limit=10"),
            Some(UpstreamRoute::ListModels)
        );
    }
}
