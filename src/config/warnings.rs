use crate::State;
use serde_json::Value;

pub(super) fn push(s: &mut State, message: String) {
    let history = &mut s.config.warnings;
    if history.front() == Some(&message) {
        return;
    }
    history.truncate(49);
    history.push_front(message.clone());
    let mut brief = message.chars().take(120).collect::<String>();
    if brief.len() < message.len() {
        brief.push('…');
    }
    s.toast(brief);
}
pub(super) fn notify(s: &mut State, method: &str, p: &Value) {
    let message = match method {
        "model/rerouted" => {
            let (Some(from), Some(to)) = (p["fromModel"].as_str(), p["toModel"].as_str()) else {
                return;
            };
            let reason = match p["reason"].as_str() {
                Some("highRiskCyberActivity") => "检测到高风险网络活动",
                Some(text) => text,
                None => "服务端策略",
            };
            format!("{reason}，模型已从 {from} 切换为 {to}")
        }
        "warning" => {
            let Some(text) = p["message"].as_str() else {
                return;
            };
            text.to_owned()
        }
        "configWarning" | "deprecationNotice" => {
            let kind = if method == "configWarning" {
                "配置警告"
            } else {
                "弃用提醒"
            };
            let details = [
                p["summary"].as_str(),
                p["details"].as_str(),
                p["path"].as_str(),
            ]
            .into_iter()
            .flatten()
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("；");
            if details.is_empty() {
                kind.into()
            } else {
                format!("{kind}：{details}")
            }
        }
        "windows/worldWritableWarning" => {
            let paths = p["samplePaths"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>();
            let total = paths.len() as u64 + p["extraCount"].as_u64().unwrap_or(0);
            let mut text = format!("Windows 检测到 {total} 个所有用户均可写入的路径");
            if !paths.is_empty() {
                text.push_str(&format!("：{}", paths.join("、")));
            }
            if p["failedScan"] == true {
                text.push_str("（部分路径扫描失败）");
            }
            text
        }
        _ => return,
    };
    push(s, message);
}
