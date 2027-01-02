use super::*;
use rune::{TextEdit, col, el, row};

#[derive(Clone, PartialEq, Eq)]
struct Market {
    name: String,
    path: Option<String>,
}
impl Market {
    fn parse(v: &Value, search: bool) -> Self {
        let (name, path) = if search {
            ("marketplaceName", "marketplacePath")
        } else {
            ("name", "path")
        };
        Self {
            name: string(&v[name]).into(),
            path: v[path].as_str().map(str::to_owned),
        }
    }
    fn plugin(&self, name: &str) -> Value {
        match &self.path {
            Some(path) => json!({"marketplacePath":path,"pluginName":name}),
            None => json!({"remoteMarketplaceName":self.name,"pluginName":name}),
        }
    }
}
struct Entry {
    market: Market,
    plugin: Value,
}
#[derive(Default, PartialEq)]
enum Filter {
    #[default]
    All,
    Market(Market),
    Installed,
    Search(String),
    Manage,
}
#[derive(Default)]
pub(super) struct Catalog {
    query: TextEdit,
    source: TextEdit,
    reference: TextEdit,
    sparse: TextEdit,
    filter: Filter,
    markets: Vec<Market>,
    entries: Vec<Entry>,
    installed: Vec<Entry>,
    results: Vec<Entry>,
    next: Option<String>,
    found: Vec<usize>,
    selected: Option<usize>,
    detail: Option<Value>,
    skill: Option<(String, Option<String>)>,
    auth: Vec<Value>,
}
impl Catalog {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }
    fn data(&self) -> &[Entry] {
        match self.filter {
            Filter::Search(_) => &self.results,
            Filter::Installed => &self.installed,
            _ => &self.entries,
        }
    }
    fn apply(&mut self) {
        self.found = self
            .data()
            .iter()
            .enumerate()
            .filter(|(_, e)| match &self.filter {
                Filter::Market(m) => &e.market == m,
                Filter::Installed => e.plugin["installed"] == true,
                _ => true,
            })
            .map(|(i, _)| i)
            .collect();
    }
    fn entry(&self, i: usize) -> &Entry {
        &self.data()[self.found[i]]
    }
}
fn clear_detail(s: &mut State) {
    s.hub.pending.remove(&Op::Plugin);
    s.hub.pending.remove(&Op::PluginSkill);
    s.hub.pending.remove(&Op::PluginSkillFile);
    let p = &mut s.hub.plugins;
    p.selected = None;
    p.detail = None;
    p.skill = None;
    s.hub.revision += 1;
}
pub(super) fn load(s: &mut State) {
    clear_detail(s);
    let p = &mut s.hub.plugins;
    p.markets.clear();
    p.entries.clear();
    p.installed.clear();
    p.results.clear();
    p.next = None;
    p.found.clear();
    let dirs = cwds(s);
    send(s, Op::Catalog, json!({"cwds":dirs,"forceRefetch":true}));
    send(s, Op::Installed, json!({"cwds":dirs}));
    if matches!(s.hub.plugins.filter, Filter::Search(_)) {
        search(s);
    }
}
fn search(s: &mut State) {
    let p = &s.hub.plugins;
    let Filter::Search(term) = &p.filter else {
        return;
    };
    send(
        s,
        Op::Search,
        json!({"cwds":cwds(s),"searchTerm":term,"cursor":p.next,"limit":40}),
    );
}
fn filter(s: &mut State, filter: Filter, tx: &mut Tx) {
    clear_detail(s);
    s.hub.pending.remove(&Op::Search);
    let p = &mut s.hub.plugins;
    p.filter = filter;
    p.next = None;
    p.results.clear();
    p.apply();
    tx.scroll_to_y("hub-plugin", 0.);
    if matches!(p.filter, Filter::Search(_)) {
        search(s);
    }
}
fn submit(s: &mut State, tx: &mut Tx) {
    if s.hub.plugins.query.is_composing() {
        return;
    }
    let q = s.hub.plugins.query.text.trim();
    filter(
        s,
        if q.is_empty() {
            Filter::All
        } else {
            Filter::Search(q.into())
        },
        tx,
    );
}
fn select(s: &mut State, i: usize) {
    clear_detail(s);
    let p = &mut s.hub.plugins;
    p.selected = Some(i);
    let e = p.entry(i);
    let params = e.market.plugin(string(&e.plugin["name"]));
    send(s, Op::Plugin, params);
}
fn show_skill(s: &mut State, i: usize) {
    let p = &mut s.hub.plugins;
    let detail = p.detail.as_ref().unwrap();
    let skill = &detail["skills"][i];
    let name = string(&skill["name"]);
    p.skill = Some((name.into(), None));
    let (op, params) = if let Some(path) = skill["path"].as_str() {
        (Op::PluginSkillFile, json!({"path":path}))
    } else {
        (
            Op::PluginSkill,
            json!({"remoteMarketplaceName":detail["marketplaceName"],"remotePluginId":detail["summary"]["remotePluginId"],"skillName":name}),
        )
    };
    send(s, op, params);
}
pub(super) fn response(s: &mut State, op: Op, r: &Value) {
    match op {
        Op::Catalog | Op::Installed => {
            problems(s, &r["marketplaceLoadErrors"], "marketplacePath");
            let p = &mut s.hub.plugins;
            let target = if op == Op::Catalog {
                &mut p.entries
            } else {
                &mut p.installed
            };
            for v in list(&r["marketplaces"]) {
                let market = Market::parse(v, false);
                if op == Op::Catalog {
                    p.markets.push(market.clone());
                }
                target.extend(list(&v["plugins"]).iter().map(|plugin| Entry {
                    market: market.clone(),
                    plugin: plugin.clone(),
                }));
            }
            if op == Op::Catalog
                && let Filter::Market(m) = &p.filter
                && !p.markets.contains(m)
            {
                p.filter = Filter::All;
            }
            p.apply();
        }
        Op::Search => {
            let p = &mut s.hub.plugins;
            p.next = r["nextCursor"].as_str().map(str::to_owned);
            p.results.extend(list(&r["data"]).iter().map(|v| Entry {
                market: Market::parse(v, true),
                plugin: v["plugin"].clone(),
            }));
            p.apply();
        }
        Op::Plugin => s.hub.plugins.detail = Some(r["plugin"].clone()),
        Op::PluginSkill | Op::PluginSkillFile => {
            let body = if op == Op::PluginSkillFile {
                skills::decode(r)
            } else {
                r["contents"]
                    .as_str()
                    .map(str::to_owned)
                    .ok_or_else(|| "暂无 Skill 正文".to_string())
            };
            match body {
                Ok(text) => s.hub.plugins.skill.as_mut().unwrap().1 = Some(text),
                Err(e) => s.hub.warn(e),
            }
        }
        Op::Install | Op::Uninstall | Op::AddMarket | Op::RemoveMarket | Op::Upgrade => {
            let message = match op {
                Op::Install => {
                    s.hub.plugins.auth = list(&r["appsNeedingAuth"]).to_vec();
                    "插件已安装"
                }
                Op::Uninstall => "插件已卸载",
                Op::AddMarket => {
                    let p = &mut s.hub.plugins;
                    p.source = TextEdit::default();
                    p.reference = TextEdit::default();
                    p.sparse = TextEdit::default();
                    if r["alreadyAdded"] == true {
                        "市场已存在"
                    } else {
                        "已添加市场"
                    }
                }
                Op::RemoveMarket => "已移除市场",
                _ => {
                    problems(s, &r["errors"], "marketplaceName");
                    if list(&r["errors"]).is_empty() {
                        "市场已更新"
                    } else {
                        "部分市场更新失败"
                    }
                }
            };
            s.toast(message);
            if visible(s, Tab::Plugins) {
                refresh(s);
            }
        }
        _ => unreachable!(),
    }
}
fn add(s: &mut State) {
    let p = &s.hub.plugins;
    let source = p.source.text.trim();
    if source.is_empty() {
        s.hub.warn("请填写市场来源");
        return;
    }
    let mut params = json!({"source":source});
    if !p.reference.text.trim().is_empty() {
        params["refName"] = json!(p.reference.text.trim());
    }
    let paths: Vec<_> = p
        .sparse
        .text
        .split(',')
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect();
    if !paths.is_empty() {
        params["sparsePaths"] = json!(paths);
    }
    send(s, Op::AddMarket, params);
}
fn market(s: &State, i: usize) -> El {
    let m = &s.hub.plugins.markets[i];
    let name = m.name.clone();
    let mut line = bar().py(7.).child(
        col()
            .grow(1.)
            .shrink()
            .min_w(0.)
            .gap(4.)
            .child(heading(&name))
            .child(note(m.path.as_deref().unwrap_or("远程市场"))),
    );
    if m.path.is_some() {
        let target = name.clone();
        line = line
            .child(action("更新", s.hub.busy(), move |s| {
                send(s, Op::Upgrade, json!({"marketplaceName":target}))
            }))
            .child(
                danger_action("移除", s.hub.busy(), move |s| {
                    confirm(
                        s,
                        format!("移除市场「{name}」？"),
                        Op::RemoveMarket,
                        json!({"marketplaceName":name}),
                    )
                })
                .key(format!("hub-remove-market-{i}")),
            );
    }
    line
}
fn manage(s: &State) -> El {
    let form = card()
        .child(heading("添加市场"))
        .child(input(
            s,
            "hub-source",
            "仓库 URL 或本地目录",
            |s| &mut s.hub.plugins.source,
            |s| &s.hub.plugins.source,
        ))
        .child(input(
            s,
            "hub-ref",
            "分支或标签（可选）",
            |s| &mut s.hub.plugins.reference,
            |s| &s.hub.plugins.reference,
        ))
        .child(input(
            s,
            "hub-sparse",
            "稀疏检出路径，多个用逗号分隔（可选）",
            |s| &mut s.hub.plugins.sparse,
            |s| &s.hub.plugins.sparse,
        ))
        .child(bar().child(primary_action("添加市场", s.hub.busy(), add).key("hub-add-market")));
    let n = s.hub.plugins.markets.len();
    let body = scroll("hub-market-list").child(form).child(
        bar()
            .child(heading("已发现的市场"))
            .child(el().grow(1.))
            .child(action("全部更新", s.hub.busy(), |s| {
                send(s, Op::Upgrade, json!({}))
            })),
    );
    if n == 0 {
        body.child(note("暂无市场"))
    } else {
        body.child(rows(s, "hub-market", n, 54., market))
    }
}
fn name(v: &Value) -> &str {
    v["interface"]["displayName"]
        .as_str()
        .unwrap_or_else(|| string(&v["name"]))
}
fn plugin(s: &State, i: usize) -> El {
    let p = &s.hub.plugins;
    let e = p.entry(i);
    let v = &e.plugin;
    let (status, tone) = if v["installed"] != true {
        ("未安装", ui::Tone::Neutral)
    } else if v["enabled"] == true {
        ("已启用", ui::Tone::Success)
    } else {
        ("已停用", ui::Tone::Warning)
    };
    item_with_badge(
        name(v),
        &e.market.name,
        Some((status, tone)),
        p.selected == Some(i),
    )
    .on_press(move |s: &mut State, tx: &mut Tx| {
        select(s, i);
        tx.scroll_to_y("hub-plugin-detail", 0.);
    })
}
fn buttons(s: &State, v: &Value) -> El {
    let busy = s.hub.busy();
    let id = string(&v["id"]).to_owned();
    let mut line = bar();
    let disabled = v["availability"] == "DISABLED_BY_ADMIN" || v["disabledReason"].is_string();
    if v["installed"] == true {
        let enable = v["enabled"] != true;
        let path = format!("plugins.{}.enabled", json!(id));
        let toggle = if enable {
            primary_action(
                "启用",
                busy || s.hub.version.is_none() || disabled,
                move |s| {
                    write(s, Op::TogglePlugin, vec![edit(path.clone(), json!(true))]);
                },
            )
        } else {
            action("停用", busy || s.hub.version.is_none(), move |s| {
                write(s, Op::TogglePlugin, vec![edit(path.clone(), json!(false))]);
            })
        };
        line = line.child(toggle.key("hub-toggle-plugin"));
        line = line.child(
            danger_action("卸载", busy, move |s| {
                confirm(
                    s,
                    format!("卸载插件「{id}」？"),
                    Op::Uninstall,
                    json!({"pluginId":id}),
                )
            })
            .key("hub-uninstall"),
        );
    } else if disabled || v["installPolicy"] == "NOT_AVAILABLE" {
        line = line.child(ui::badge(
            match string(&v["disabledReason"]) {
                "disabled_by_admin" => "管理员已停用",
                "plan_not_eligible" => "当前套餐不支持",
                "required_app_unavailable" => "所需应用不可用",
                _ => "暂不可安装",
            },
            ui::Tone::Warning,
        ));
    } else {
        let p = &s.hub.plugins;
        let e = p.entry(p.selected.unwrap());
        let params = e.market.plugin(string(&v["name"]));
        let prompt = format!("从「{}」安装插件「{}」？", e.market.name, name(v));
        line = line.child(
            primary_action("安装", busy, move |s| {
                confirm(s, prompt.clone(), Op::Install, params.clone())
            })
            .key("hub-install"),
        );
    }
    line
}
fn plugin_skill(s: &State, i: usize) -> El {
    let detail = s.hub.plugins.detail.as_ref().unwrap();
    let skill = &detail["skills"][i];
    let mut header = bar().child(heading(string(&skill["name"])).grow(1.).shrink().min_w(0.));
    if skill["path"].is_string() || detail["summary"]["remotePluginId"].is_string() {
        header = header.child(button("查看正文").on_press(move |s: &mut State| show_skill(s, i)));
    }
    col()
        .w_full()
        .gap(3.)
        .py(6.)
        .child(header)
        .child(note(string(&skill["description"])))
}
fn detail(s: &State) -> El {
    let p = &s.hub.plugins;
    let Some(d) = &p.detail else {
        return empty(s, "选择插件查看详情");
    };
    if let Some((name, text)) = &p.skill {
        let mut body = scroll("hub-plugin-skill-body").child(
            bar()
                .child(button("返回插件").on_press(|s: &mut State| {
                    s.hub.pending.remove(&Op::PluginSkill);
                    s.hub.pending.remove(&Op::PluginSkillFile);
                    s.hub.plugins.skill = None;
                }))
                .child(heading(name)),
        );
        if let Some(text) = text {
            body = body.child(note(text));
        }
        return body;
    }
    let v = &d["summary"];
    let mut header = card().child(heading(name(v))).child(
        row()
            .w_full()
            .center_y()
            .flex_wrap()
            .gap(6.)
            .child(ui::badge(string(&d["marketplaceName"]), ui::Tone::Neutral))
            .child(ui::badge(string(&v["id"]), ui::Tone::Neutral)),
    );
    for text in [
        v["localVersion"].as_str().or(v["version"].as_str()),
        v["interface"]["developerName"].as_str(),
        d["description"]
            .as_str()
            .or(v["interface"]["longDescription"].as_str())
            .or(v["interface"]["shortDescription"].as_str()),
    ]
    .into_iter()
    .flatten()
    {
        header = header.child(note(text));
    }
    let mut body = scroll("hub-plugin-detail").child(header.child(buttons(s, v)));
    for (label, field, property) in [
        ("MCP", "mcpServers", None),
        ("Hooks", "hooks", Some("eventName")),
        ("应用", "apps", Some("name")),
    ] {
        let values: Vec<_> = list(&d[field])
            .iter()
            .map(|x| string(property.map_or(x, |k| &x[k])))
            .collect();
        if !values.is_empty() {
            body = body.child(ui::kv_text(label, values.join("、")));
        }
    }
    let n = list(&d["skills"]).len();
    if n > 0 {
        body = body
            .child(
                bar()
                    .child(heading("包含的 Skills"))
                    .child(ui::badge(n.to_string(), ui::Tone::Neutral).h(20.).px(7.)),
            )
            .child(rows(s, "hub-plugin-skill", n, 56., plugin_skill));
    }
    body
}
fn tabs(s: &State) -> El {
    let p = &s.hub.plugins;
    let mut tabs = bar()
        .h(36.)
        .scroll_x()
        .scroll_x_wheel(true)
        .child(
            choice("全部", p.filter == Filter::All)
                .on_press(|s: &mut State, tx: &mut Tx| filter(s, Filter::All, tx)),
        )
        .child(
            choice("已安装", p.filter == Filter::Installed)
                .key("hub-installed")
                .on_press(|s: &mut State, tx: &mut Tx| filter(s, Filter::Installed, tx)),
        )
        .child(
            choice("管理市场", p.filter == Filter::Manage)
                .key("hub-manage")
                .on_press(|s: &mut State, tx: &mut Tx| filter(s, Filter::Manage, tx)),
        );
    for market in &p.markets {
        let m = market.clone();
        let active = matches!(&p.filter,Filter::Market(active) if active==&m);
        tabs = tabs.child(
            choice(&m.name, active).on_press(move |s: &mut State, tx: &mut Tx| {
                filter(s, Filter::Market(m.clone()), tx)
            }),
        );
    }
    tabs
}
pub(super) fn view(s: &State) -> El {
    let p = &s.hub.plugins;
    let mut content = column().child(tabs(s));
    if p.filter == Filter::Manage {
        return content.child(manage(s));
    }
    if !p.auth.is_empty() {
        let names = p
            .auth
            .iter()
            .map(|a| string(&a["name"]))
            .collect::<Vec<_>>()
            .join("、");
        content = content.child(
            bar()
                .child(ui::badge("需授权应用", ui::Tone::Warning).h(20.).px(7.))
                .child(note(names).grow(1.).shrink())
                .child(
                    ui::ghost("知道了")
                        .h(27.)
                        .px(9.)
                        .on_press(|s: &mut State| s.hub.plugins.auth.clear()),
                ),
        );
    }
    let query = ui::search(&p.query, "hub-plugin-query", "搜索插件")
        .label("搜索插件")
        .on_edit(|s: &mut State| &mut s.hub.plugins.query)
        .on_submit(submit);
    let mut left = col().w(268.).h_full().gap(8.).child(
        bar()
            .child(col().grow(1.).shrink().min_w(0.).child(query))
            .child(
                ui::secondary("搜索")
                    .h(36.)
                    .px(11.)
                    .key("hub-plugin-search")
                    .on_press(submit),
            ),
    );
    if let Filter::Search(term) = &p.filter {
        left = left.child(
            row()
                .w_full()
                .center_y()
                .gap(6.)
                .child(ui::badge("搜索", ui::Tone::Accent).h(19.).px(6.))
                .child(note(term).grow(1.).shrink().truncate()),
        );
    }
    left = left.child(index(
        s,
        "hub-plugin",
        p.found.len(),
        p.selected,
        plugin,
        select,
        "暂无匹配的插件",
    ));
    if p.next.is_some() && !s.hub.pending.contains_key(&Op::Search) {
        left = left.child(button("加载更多").on_press(search));
    }
    content.child(
        row()
            .w_full()
            .grow(1.)
            .shrink()
            .min_h(0.)
            .gap(14.)
            .child(left)
            .child(column().child(detail(s))),
    )
}
