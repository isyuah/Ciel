use super::*;

pub(super) fn plan_name(value: &str) -> &str {
    match value {
        "free" => "Free",
        "go" => "Go",
        "plus" => "Plus",
        "pro" => "Pro",
        "prolite" => "Pro Lite",
        "promax" => "Pro Max",
        "team" => "Team",
        "business" | "self_serve_business_prolite" | "self_serve_business_usage_based" => {
            "Business"
        }
        "enterprise" | "ent26" | "enterprise_cbp_automation" | "enterprise_cbp_usage_based" => {
            "Enterprise"
        }
        "edu" | "edu_plus" | "edu_pro" => "Education",
        "sci" | "sci_plus" => "Science",
        "unknown" => "未知套餐",
        "hc_consumption" => "用量计费",
        "law" => "法律",
        "finserv" => "金融服务",
        _ => value,
    }
}
pub(super) fn plan_tone(value: &str) -> Tone {
    match value {
        "plus" | "go" | "edu" | "edu_plus" | "sci" => Tone::Accent,
        "pro" | "prolite" | "promax" | "edu_pro" | "sci_plus" => Tone::Success,
        "team"
        | "business"
        | "self_serve_business_prolite"
        | "self_serve_business_usage_based"
        | "enterprise"
        | "ent26"
        | "enterprise_cbp_automation"
        | "enterprise_cbp_usage_based" => Tone::Warning,
        _ => Tone::Neutral,
    }
}
pub(super) fn logged(s: &State) -> bool {
    s.account
        .profile
        .as_ref()
        .is_some_and(|p| p.account.is_some())
        || s.account.local_chatgpt_session().is_some()
}
pub(super) fn active_provider(s: &State) -> Option<&str> {
    s.config.values["model_provider"]
        .as_str()
        .filter(|v| !v.is_empty() && *v != "openai")
}
pub(super) fn session_title(session: &Session) -> String {
    let name = session
        .display_name
        .as_deref()
        .filter(|name| !name.is_empty());
    match (name, session.email.as_deref()) {
        (Some(name), Some(email)) if name != email => format!("{name} ({email})"),
        (name, email) => name.or(email).unwrap_or("ChatGPT 账户").to_owned(),
    }
}
pub(in crate::account) struct AccountSummary {
    pub(in crate::account) who: String,
    pub(in crate::account) plan: Option<(String, Tone)>,
    pub(super) workspace: Option<String>,
    pub(super) status: (String, Tone),
}
impl AccountSummary {
    fn state(who: &str, status: impl Into<String>, tone: Tone) -> Self {
        Self {
            who: who.into(),
            plan: None,
            workspace: None,
            status: (status.into(), tone),
        }
    }
    fn configured(who: &str, provider: &str) -> Self {
        Self {
            plan: Some((provider.into(), Tone::Accent)),
            ..Self::state(who, "已配置", Tone::Success)
        }
    }
}
pub(in crate::account) fn account_summary(s: &State) -> AccountSummary {
    if !s.rpc.ready {
        return AccountSummary::state("Codex 未连接", "未连接", Tone::Danger);
    }
    let Some(profile) = &s.account.profile else {
        return if s.account.errors.contains_key(&Op::Read) {
            AccountSummary::state("账户状态未知", "读取失败", Tone::Danger)
        } else {
            AccountSummary::state("正在同步账户信息…", "同步中", Tone::Warning)
        };
    };
    match &profile.account {
        Some(Identity::Chatgpt {
            email,
            plan_type,
            workspace_name,
        }) => {
            let who = email.as_deref().unwrap_or("ChatGPT 账户").to_owned();
            let tier = (plan_name(plan_type).to_owned(), plan_tone(plan_type));
            let ws = workspace_name
                .as_deref()
                .filter(|v| !v.is_empty())
                .map(str::to_owned);
            AccountSummary {
                who,
                plan: Some(tier),
                workspace: ws,
                status: ("已登录".into(), Tone::Success),
            }
        }
        Some(Identity::ApiKey) => AccountSummary::configured("OpenAI API Key", "API Key"),
        Some(Identity::Bedrock) => AccountSummary::configured("Amazon Bedrock", "Bedrock"),
        Some(Identity::Gcp) => AccountSummary::configured("Google Cloud", "GCP"),
        None => {
            if let Some(session) = s.account.local_chatgpt_session() {
                let who = session
                    .email
                    .as_deref()
                    .or(session.display_name.as_deref())
                    .unwrap_or("ChatGPT 账户")
                    .to_owned();
                let tier = s
                    .account
                    .quota
                    .as_ref()
                    .and_then(|q| q.plan_type())
                    .map(|p| (plan_name(p).to_owned(), plan_tone(p)));
                let status = if let Some(p) = active_provider(s) {
                    (format!("本地会话（当前走 {p}）"), Tone::Accent)
                } else {
                    ("本地已登录会话".into(), Tone::Accent)
                };
                AccountSummary {
                    who,
                    plan: tier,
                    workspace: None,
                    status,
                }
            } else if profile.requires_openai_auth {
                AccountSummary::state("尚未登录 OpenAI 账户", "需要登录", Tone::Warning)
            } else if let Some(p) = active_provider(s) {
                AccountSummary::state(
                    "未绑定官方 ChatGPT 账户",
                    format!("外部供应商 {p}"),
                    Tone::Neutral,
                )
            } else {
                AccountSummary::state("尚未登录", "未登录", Tone::Neutral)
            }
        }
    }
}
