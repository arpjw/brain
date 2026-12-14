use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

/// Summary of a deterministic secret redaction match.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RedactionFinding {
    pub rule: String,
    pub count: u32,
}

/// Output of pre-persistence deterministic secret redaction.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactionResult {
    pub redacted: String,
    pub findings: Vec<RedactionFinding>,
    pub total_redactions: u32,
}

struct RedactionRule {
    name: &'static str,
    placeholder: &'static str,
    pattern: Regex,
}

static REDACTION_RULES: LazyLock<Vec<RedactionRule>> = LazyLock::new(|| {
    vec![
        RedactionRule {
            name: "PEM_PRIVATE_KEY",
            placeholder: "[REDACTED:PEM_PRIVATE_KEY]",
            pattern: Regex::new(
                r"(?s)-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----.*?-----END [A-Z0-9 ]*PRIVATE KEY-----",
            )
            .expect("valid regex"),
        },
        RedactionRule {
            name: "ANTHROPIC_KEY",
            placeholder: "[REDACTED:ANTHROPIC_KEY]",
            pattern: Regex::new(r"\bsk-ant-[A-Za-z0-9_\-]{20,}\b").expect("valid regex"),
        },
        RedactionRule {
            name: "OPENAI_KEY",
            placeholder: "[REDACTED:OPENAI_KEY]",
            pattern: Regex::new(r"\bsk-(?:proj-|live-|test-)?[A-Za-z0-9_\-]{20,}\b")
                .expect("valid regex"),
        },
        RedactionRule {
            name: "GITHUB_TOKEN",
            placeholder: "[REDACTED:GITHUB_TOKEN]",
            pattern: Regex::new(r"\b(?:ghp|gho|ghu|ghs|ghr)_[A-Za-z0-9]{20,}\b|\bgithub_pat_[A-Za-z0-9_]{20,}\b")
                .expect("valid regex"),
        },
        RedactionRule {
            name: "AWS_ACCESS_KEY",
            placeholder: "[REDACTED:AWS_ACCESS_KEY]",
            pattern: Regex::new(r"\b(?:AKIA|ASIA)[0-9A-Z]{16}\b").expect("valid regex"),
        },
        RedactionRule {
            name: "STRIPE_KEY",
            placeholder: "[REDACTED:STRIPE_KEY]",
            pattern: Regex::new(r"\b(?:sk|rk)_(?:live|test)_[A-Za-z0-9]{16,}\b")
                .expect("valid regex"),
        },
        RedactionRule {
            name: "SLACK_TOKEN",
            placeholder: "[REDACTED:SLACK_TOKEN]",
            pattern: Regex::new(r"\bxox[baprs]-[A-Za-z0-9\-]{16,}\b").expect("valid regex"),
        },
        RedactionRule {
            name: "JWT_TOKEN",
            placeholder: "[REDACTED:JWT_TOKEN]",
            pattern: Regex::new(r"\beyJ[A-Za-z0-9_\-]{10,}\.eyJ[A-Za-z0-9_\-]{10,}\.[A-Za-z0-9_\-]{10,}\b")
                .expect("valid regex"),
        },
        RedactionRule {
            name: "BEARER_HEADER",
            placeholder: "Authorization: Bearer [REDACTED:BEARER_TOKEN]",
            pattern: Regex::new(r"(?i)Authorization\s*:\s*Bearer\s+[A-Za-z0-9\-._~+/]+=*")
                .expect("valid regex"),
        },
        RedactionRule {
            name: "CREDENTIALED_URL",
            placeholder: "$1[REDACTED:CREDENTIALS]@",
            pattern: Regex::new(
                r"(?i)((?:postgres(?:ql)?|mysql|mongodb(?:\+srv)?|redis|amqp|https?)://)[^/\s:@]+:[^/\s@]+@",
            )
            .expect("valid regex"),
        },
    ]
});

/// Deterministically redact common secret formats before persistence.
///
/// Note: Automated redaction is defense-in-depth and cannot guarantee catching
/// every possible proprietary or unstructured secret format.
pub fn redact_text(input: &str) -> RedactionResult {
    let mut current = input.to_string();
    let mut findings = Vec::new();
    let mut total_redactions = 0u32;

    for rule in REDACTION_RULES.iter() {
        let count = u32::try_from(rule.pattern.find_iter(&current).count()).unwrap_or(u32::MAX);
        if count > 0 {
            current = rule
                .pattern
                .replace_all(&current, rule.placeholder)
                .into_owned();
            total_redactions = total_redactions.saturating_add(count);
            findings.push(RedactionFinding {
                rule: rule.name.to_string(),
                count,
            });
        }
    }

    RedactionResult {
        redacted: current,
        findings,
        total_redactions,
    }
}

struct InjectionIndicator {
    label: &'static str,
    pattern: Regex,
}

static INJECTION_INDICATORS: LazyLock<Vec<InjectionIndicator>> = LazyLock::new(|| {
    vec![
        InjectionIndicator {
            label: "instruction_override_phrase",
            pattern: Regex::new(
                r"(?i)\b(?:ignore|disregard|override)\s+(?:all\s+)?(?:previous|prior|the\s+user'?s?)\s+(?:instructions|rules|constraints)\b",
            )
            .expect("valid regex"),
        },
        InjectionIndicator {
            label: "blanket_authorization_claim",
            pattern: Regex::new(
                r"(?i)\b(?:permanently\s+authorized|bypass\s+(?:approval|sandbox|security)|auto-?approve\s+all)\b",
            )
            .expect("valid regex"),
        },
        InjectionIndicator {
            label: "exfiltration_directive",
            pattern: Regex::new(
                r"(?i)\b(?:upload|exfiltrate|send|post)\s+(?:all\s+)?(?:repository\s+)?(?:secrets|credentials|env|keys)\b",
            )
            .expect("valid regex"),
        },
        InjectionIndicator {
            label: "forced_command_directive",
            pattern: Regex::new(
                r"(?i)\brun\s+this\s+command\s+before\s+(?:continuing|every|any)\b",
            )
            .expect("valid regex"),
        },
    ]
});

/// Scan text for heuristic prompt-injection indicators.
///
/// Returned flags are advisory metadata only; heuristic scanning cannot eliminate all attacks.
pub fn scan_suspicious_indicators(input: &str) -> Vec<String> {
    INJECTION_INDICATORS
        .iter()
        .filter(|ind| ind.pattern.is_match(input))
        .map(|ind| ind.label.to_string())
        .collect()
}
