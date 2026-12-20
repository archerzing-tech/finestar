#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpstreamRoute {
    ListModels,
    GetModel,
    ChatCompletions,
    Responses,
    Messages,
    MediaModels,
    MediaUpload,
    MediaAsset,
    MediaJobs,
    MediaJob,
    MediaJobCancel,
    MediaJobContent,
}

impl UpstreamRoute {
    pub fn is_inference(self) -> bool {
        matches!(
            self,
            UpstreamRoute::ChatCompletions | UpstreamRoute::Responses | UpstreamRoute::Messages
        )
    }

    pub fn is_media(self) -> bool {
        matches!(
            self,
            UpstreamRoute::MediaModels
                | UpstreamRoute::MediaUpload
                | UpstreamRoute::MediaAsset
                | UpstreamRoute::MediaJobs
                | UpstreamRoute::MediaJob
                | UpstreamRoute::MediaJobCancel
                | UpstreamRoute::MediaJobContent
        )
    }
}

fn valid_media_id(id: &str) -> bool {
    id.len() == 16 && id.chars().all(|c| c.is_ascii_hexdigit())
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
        ("GET", "/v1/media/models") => Some(UpstreamRoute::MediaModels),
        ("POST", "/v1/media/assets") => Some(UpstreamRoute::MediaUpload),
        ("GET", p) if p.starts_with("/v1/media/assets/") => {
            let id = &p["/v1/media/assets/".len()..];
            valid_media_id(id).then_some(UpstreamRoute::MediaAsset)
        }
        ("GET", "/v1/media/jobs") | ("POST", "/v1/media/jobs") => Some(UpstreamRoute::MediaJobs),
        ("GET", p) if p.starts_with("/v1/media/jobs/") => {
            let rest = &p["/v1/media/jobs/".len()..];
            if let Some(id) = rest.strip_suffix("/content") {
                valid_media_id(id).then_some(UpstreamRoute::MediaJobContent)
            } else if let Some(id) = rest.strip_suffix("/cancel") {
                valid_media_id(id).then_some(UpstreamRoute::MediaJobCancel)
            } else {
                valid_media_id(rest).then_some(UpstreamRoute::MediaJob)
            }
        }
        ("POST", p) if p.starts_with("/v1/media/jobs/") && p.ends_with("/cancel") => {
            let id = p
                .trim_start_matches("/v1/media/jobs/")
                .trim_end_matches("/cancel");
            valid_media_id(id).then_some(UpstreamRoute::MediaJobCancel)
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
    fn allows_only_whitelisted_media_routes() {
        assert_eq!(match_route("GET", "/v1/media/models"), Some(UpstreamRoute::MediaModels));
        assert_eq!(match_route("POST", "/v1/media/assets"), Some(UpstreamRoute::MediaUpload));
        assert_eq!(match_route("GET", "/v1/media/assets/0123456789abcdef"), Some(UpstreamRoute::MediaAsset));
        assert_eq!(match_route("GET", "/v1/media/jobs"), Some(UpstreamRoute::MediaJobs));
        assert_eq!(match_route("POST", "/v1/media/jobs"), Some(UpstreamRoute::MediaJobs));
        assert_eq!(match_route("GET", "/v1/media/jobs/0123456789abcdef"), Some(UpstreamRoute::MediaJob));
        assert_eq!(match_route("POST", "/v1/media/jobs/0123456789abcdef/cancel"), Some(UpstreamRoute::MediaJobCancel));
        assert_eq!(match_route("GET", "/v1/media/jobs/0123456789abcdef/content"), Some(UpstreamRoute::MediaJobContent));
        for (m, p) in [
            ("GET", "/api/media/jobs"),
            ("POST", "/v1/media/jobs/0123456789abcdef/retry"),
            ("DELETE", "/v1/media/jobs/0123456789abcdef"),
            ("POST", "/v1/media/models"),
            ("GET", "/v1/media/jobs/not-an-id"),
            ("GET", "/v1/media/jobs/0123456789abcdef/../settings"),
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
