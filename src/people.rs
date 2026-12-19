//! 人员档案：数据形状、字段定义、脱敏与导出。
//!
//! 这个模块**不依赖 GPUI**，所以 `testkit` 能直接跑它的测试（同 `views.rs` 的理由：
//! 只有点进去才看得见的行为，一律先做成纯函数）。
//!
//! ## 为什么敏感字段要单独一个 FieldKind
//! 策略是「存真值，但导出永久排除」。这个保证必须落在**函数层**，不能落在界面上：
//! 导出对话框少画一个勾选框只是「看起来安全」，`exportable()` 把 Secret 过滤掉才是
//! 「导不出来」。将来任何人加一条新的导出路径，只要走这个函数就自动带上保护。
//!
//! ## 为什么自定义字段是全局列
//! 要「全量展示 + 导出」，表格必须有稳定表头。若每个人自己长一套字段，
//! 列对不齐、导出要为每人单独拼，最后一定出错。所以字段定义存在
//! `AppData.person_fields`，人只存值。

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// 字段类型。`Secret` 不是「显示样式」，而是**导出策略**——它决定这一列能不能进文件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum FieldKind {
    #[default]
    Text,
    Number,
    Date,
    Enum,
    /// 敏感：界面默认打码，且**永不进导出**。
    Secret,
}

impl FieldKind {
    pub fn label(self) -> &'static str {
        match self {
            FieldKind::Text => "文本",
            FieldKind::Number => "数字",
            FieldKind::Date => "日期",
            FieldKind::Enum => "下拉",
            FieldKind::Secret => "敏感",
        }
    }
}

/// 一列的定义。`key` 是稳定标识，改名只动 `label`，不动 `key`——
/// 否则用户改个列名就把已有数据全变成孤儿。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PersonField {
    pub key: String,
    pub label: String,
    #[serde(default)]
    pub kind: FieldKind,
    /// `Enum` 类型的候选值。
    #[serde(default)]
    pub options: Vec<String>,
    /// 内置列不可删除，只可改显示名。老数据文件里没有这些 key 就补上。
    #[serde(default)]
    pub builtin: bool,
}

/// 内置列的 key。写死成常量，避免各处拼字符串拼错。
pub const K_NAME: &str = "name";
pub const K_PHONE: &str = "phone";
pub const K_ID_CARD: &str = "id_card";
pub const K_ENTRY: &str = "entry_date";
pub const K_DESKTOP_USER: &str = "desktop_user";
pub const K_DESKTOP_PASS: &str = "desktop_pass";
pub const K_DESKTOP_IP: &str = "desktop_ip";
pub const K_HOST_TYPE: &str = "host_type";
pub const K_ASSET: &str = "asset_no";
pub const K_NOTES: &str = "notes";

/// 自定义字段 key 的前缀。用前缀区分「落在结构体字段」和「落在 extra」，
/// 就不用再维护一张映射表，也就少一处会漏同步的地方。
pub const EXTRA_PREFIX: &str = "x_";

/// 默认列定义。顺序 = 表格从左到右。
pub fn default_fields() -> Vec<PersonField> {
    vec![
        PersonField { key: K_NAME.into(), label: "姓名".into(), kind: FieldKind::Text, options: vec![], builtin: true },
        PersonField { key: K_PHONE.into(), label: "手机".into(), kind: FieldKind::Text, options: vec![], builtin: true },
        PersonField { key: K_ID_CARD.into(), label: "身份证".into(), kind: FieldKind::Secret, options: vec![], builtin: true },
        PersonField { key: K_ENTRY.into(), label: "入场时间".into(), kind: FieldKind::Date, options: vec![], builtin: true },
        PersonField { key: K_DESKTOP_USER.into(), label: "桌面账号".into(), kind: FieldKind::Text, options: vec![], builtin: true },
        PersonField { key: K_DESKTOP_PASS.into(), label: "桌面密码".into(), kind: FieldKind::Secret, options: vec![], builtin: true },
        PersonField { key: K_DESKTOP_IP.into(), label: "桌面IP".into(), kind: FieldKind::Text, options: vec![], builtin: true },
        PersonField {
            key: K_HOST_TYPE.into(),
            label: "主机类型".into(),
            kind: FieldKind::Enum,
            options: vec!["台式机".into(), "笔记本".into(), "云桌面".into(), "待分配".into()],
            builtin: true,
        },
        PersonField { key: K_ASSET.into(), label: "资产编号".into(), kind: FieldKind::Text, options: vec![], builtin: true },
        PersonField { key: K_NOTES.into(), label: "备注".into(), kind: FieldKind::Text, options: vec![], builtin: true },
    ]
}

/// 一条人员档案。
///
/// 内置列是具名字段（类型明确、读写不会拼错 key），自定义列进 `extra`。
/// 用 `BTreeMap` 而不是 `HashMap`：导出和渲染都要稳定顺序，
/// 哈希顺序会让同一份数据两次导出列序不同。
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Person {
    pub id: u64,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub phone: String,
    #[serde(default)]
    pub id_card: String,
    #[serde(default)]
    pub entry_date: String,
    #[serde(default)]
    pub desktop_user: String,
    #[serde(default)]
    pub desktop_pass: String,
    #[serde(default)]
    pub desktop_ip: String,
    #[serde(default)]
    pub host_type: String,
    #[serde(default)]
    pub asset_no: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

impl Person {
    pub fn new(id: u64, name: &str) -> Self {
        Self { id, name: name.trim().to_string(), ..Default::default() }
    }

    /// 按列 key 取值。未知 key 返回空串而不是 panic——表格渲染会遍历所有列，
    /// 数据里多出来的历史 key 不该把界面打断。
    pub fn get(&self, key: &str) -> &str {
        match key {
            K_NAME => &self.name,
            K_PHONE => &self.phone,
            K_ID_CARD => &self.id_card,
            K_ENTRY => &self.entry_date,
            K_DESKTOP_USER => &self.desktop_user,
            K_DESKTOP_PASS => &self.desktop_pass,
            K_DESKTOP_IP => &self.desktop_ip,
            K_HOST_TYPE => &self.host_type,
            K_ASSET => &self.asset_no,
            K_NOTES => &self.notes,
            _ => self.extra.get(key).map(|s| s.as_str()).unwrap_or(""),
        }
    }

    /// 按列 key 写值，自动 trim。返回 false 表示这列不可写（如姓名要走改名流程）。
    pub fn set(&mut self, key: &str, value: &str) -> bool {
        if key == K_NAME {
            return false;
        }
        let v = value.trim().to_string();
        match key {
            K_PHONE => self.phone = v,
            K_ID_CARD => self.id_card = v,
            K_ENTRY => self.entry_date = v,
            K_DESKTOP_USER => self.desktop_user = v,
            K_DESKTOP_PASS => self.desktop_pass = v,
            K_DESKTOP_IP => self.desktop_ip = v,
            K_HOST_TYPE => self.host_type = v,
            K_ASSET => self.asset_no = v,
            K_NOTES => self.notes = v,
            _ if key.starts_with(EXTRA_PREFIX) => {
                self.extra.insert(key.to_string(), v);
            }
            _ => return false,
        }
        true
    }
}

/// 姓名是否与该人的档案对得上。联动只做名字匹配，不做账号体系。
pub fn matches_owner(person: &Person, owner: &str) -> bool {
    let o = owner.trim();
    !o.is_empty() && person.name.trim() == o
}

/// 脱敏显示。
///
/// 身份证保留前 4 后 4，方便辨认是哪一位；**密码一律定长掩码**，
/// 因为长度本身就是信息（6 位和 16 位的密码强度差别，没必要显示给路过的人）。
pub fn mask(kind: FieldKind, value: &str) -> String {
    if kind != FieldKind::Secret {
        return value.to_string();
    }
    if value.is_empty() {
        return String::new();
    }
    let chars: Vec<char> = value.chars().collect();
    if chars.len() >= 15 && chars.iter().all(|c| c.is_ascii_digit() || *c == 'X' || *c == 'x') {
        let head: String = chars.iter().take(4).collect();
        let tail: String = chars.iter().rev().take(4).collect::<String>();
        let tail: String = tail.chars().rev().collect();
        return format!("{}{}{}", head, "*".repeat(chars.len() - 8), tail);
    }
    "•".repeat(6)
}

/// 导出允许出现的列。**这是策略②的唯一执行点。**
pub fn exportable<'a>(fields: &'a [PersonField]) -> Vec<&'a PersonField> {
    fields.iter().filter(|f| f.kind != FieldKind::Secret).collect()
}

/// 挡 CSV 公式注入。
///
/// 用户填的字段值如果以 `=` `+` `-` `@` 开头，Excel / WPS 打开时会**当成公式执行**。
/// 台账里出现 `=HYPERLINK(...)` 这类内容完全可能是无心之失，也可能是别人递来的表格，
/// 所以导出时一律前缀单引号强制它留在文本态。
fn csv_cell(v: &str) -> String {
    let needs_guard = v.starts_with(['=', '+', '-', '@', '\t', '\r']);
    let body = if needs_guard { format!("'{v}") } else { v.to_string() };
    if body.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", body.replace('"', "\"\""))
    } else {
        body
    }
}

/// 生成 CSV 文本。
///
/// `open_counts` 给「在办任务数」这一列——它由调用方从任务里算出来传进来，
/// 本模块不碰任务数据，保持人员逻辑与清单逻辑的边界。
///
/// 返回值自带 UTF-8 BOM：不带 BOM 的 UTF-8 CSV 在中文版 Excel 里中文会变乱码，
/// 而用户看到乱码的第一反应是「导出坏了」。
pub fn to_csv(persons: &[Person], fields: &[PersonField], open_counts: impl Fn(&str) -> usize) -> String {
    let cols = exportable(fields);
    let mut out = String::from("\u{feff}");
    let mut head: Vec<String> = cols.iter().map(|f| csv_cell(&f.label)).collect();
    head.push("在办任务数".to_string());
    out.push_str(&head.join(","));
    out.push_str("\r\n");
    for p in persons {
        let mut row: Vec<String> = cols.iter().map(|f| csv_cell(p.get(&f.key))).collect();
        row.push(open_counts(&p.name).to_string());
        out.push_str(&row.join(","));
        out.push_str("\r\n");
    }
    out
}

/// 删列前的影响评估：有几条数据会被连带清掉。
/// 静默删列等于静默删数据，所以这个数字必须摆在确认框里。
pub fn filled_count(persons: &[Person], key: &str) -> usize {
    persons.iter().filter(|p| !p.get(key).is_empty()).count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn persons() -> Vec<Person> {
        let mut a = Person::new(1, "张三");
        a.phone = "13800002210".into();
        a.id_card = "330102199001011234".into();
        a.desktop_pass = "Zs@2025".into();
        a.desktop_ip = "10.20.31.44".into();
        a.host_type = "台式机".into();
        let mut b = Person::new(2, "李四");
        b.phone = "13900008802".into();
        b.id_card = "330203198805050817".into();
        b.desktop_pass = "Li#8805".into();
        vec![a, b]
    }

    #[test]
    fn export_never_carries_secret_columns() {
        // 策略②的核心不变式。注意是拿**全量字段**去导出——
        // 调用方没有「要不要带敏感列」这个参数，所以也没有传错的可能。
        let csv = to_csv(&persons(), &default_fields(), |_| 0);
        assert!(!csv.contains("身份证"), "表头漏了身份证");
        assert!(!csv.contains("密码"), "表头漏了密码");
        assert!(!csv.contains("330102199001011234"), "正文漏了身份证号");
        assert!(!csv.contains("Zs@2025") && !csv.contains("Li#8805"), "正文漏了密码");
        assert!(csv.contains("张三") && csv.contains("13800002210"), "普通列照常导出");
    }

    #[test]
    fn a_later_added_secret_field_is_also_excluded() {
        // 过滤必须按 kind 判定，不能按内置 key 名单——
        // 用户新加的「银行卡号」选敏感后同样不能进导出。
        let mut f = default_fields();
        f.push(PersonField {
            key: format!("{EXTRA_PREFIX}bank"),
            label: "银行卡号".into(),
            kind: FieldKind::Secret,
            options: vec![],
            builtin: false,
        });
        let mut ps = persons();
        ps[0].extra.insert(format!("{EXTRA_PREFIX}bank"), "6222021234567890".into());
        let csv = to_csv(&ps, &f, |_| 0);
        assert!(!csv.contains("银行卡号"), "自定义敏感列进了表头");
        assert!(!csv.contains("6222021234567890"), "自定义敏感值进了正文");
    }

    #[test]
    fn exportable_drops_only_secrets() {
        let f = default_fields();
        let names: Vec<&str> = exportable(&f).iter().map(|x| x.key.as_str()).collect();
        assert!(!names.contains(&K_ID_CARD));
        assert!(!names.contains(&K_DESKTOP_PASS));
        assert!(names.contains(&K_NAME) && names.contains(&K_ASSET));
        assert_eq!(names.len(), f.len() - 2);
    }

    #[test]
    fn csv_starts_with_bom_for_excel() {
        let csv = to_csv(&persons(), &default_fields(), |_| 0);
        assert!(csv.starts_with('\u{feff}'), "缺 BOM，中文版 Excel 打开会乱码");
        assert!(csv.ends_with("\r\n"), "CSV 行尾用 CRLF 兼容性最好");
    }

    #[test]
    fn formula_injection_is_neutralised() {
        // 以 = + - @ 开头的值会被 Excel 当公式执行，必须前缀单引号。
        let mut p = Person::new(1, "张三");
        p.notes = "=HYPERLINK(\"http://evil\",\"点我\")".into();
        let csv = to_csv(&[p], &default_fields(), |_| 0);
        let line = csv.lines().find(|l| l.contains("HYPERLINK")).unwrap();
        // 期望形态：整体加引号，引号内先放一个单引号把公式降级成文本
        //   "'=HYPERLINK(""http://evil"",""点我"")"
        assert!(line.contains("\"'="), "公式没有被降级：{line}");
        // 内嵌引号要按 CSV 规则双写
        assert!(line.contains("\"\"http"), "内嵌引号未转义：{line}");
    }

    #[test]
    fn plain_values_are_not_quoted_or_guarded() {
        let mut p = Person::new(1, "张三");
        p.asset_no = "ZC-2025-0331".into();
        let csv = to_csv(&[p], &default_fields(), |_| 0);
        assert!(csv.contains("ZC-2025-0331"), "普通值不该被改动");
        assert!(!csv.contains("'ZC"), "不该有多余的守卫前缀");
    }

    #[test]
    fn comma_and_newline_in_values_get_quoted() {
        let mut p = Person::new(1, "张三");
        p.notes = "A,B\nC".into();
        let csv = to_csv(&[p], &default_fields(), |_| 0);
        assert!(csv.contains("\"A,B\nC\""), "含逗号/换行的值必须整体加引号");
    }

    #[test]
    fn id_card_mask_keeps_head_and_tail_password_mask_does_not_leak_length() {
        assert_eq!(mask(FieldKind::Secret, "330102199001011234"), format!("3301{}1234", "*".repeat(10)));
        // 密码一律定长：真实长度是信息
        assert_eq!(mask(FieldKind::Secret, "ab"), "••••••");
        assert_eq!(mask(FieldKind::Secret, "a-very-long-passphrase"), "••••••");
        assert_eq!(mask(FieldKind::Secret, ""), "");
        // 非敏感列原样返回
        assert_eq!(mask(FieldKind::Text, "10.20.31.44"), "10.20.31.44");
    }

    #[test]
    fn name_is_not_directly_writable() {
        // 改名要同步任务负责人，必须走确认流程，不能由表格单元格直接改。
        let mut p = Person::new(1, "张三");
        assert!(!p.set(K_NAME, "张三三"));
        assert_eq!(p.name, "张三");
        assert!(p.set(K_PHONE, "13800000000"));
        assert_eq!(p.phone, "13800000000");
    }

    #[test]
    fn custom_field_round_trips_through_extra() {
        let mut p = Person::new(1, "张三");
        let key = format!("{EXTRA_PREFIX}seat");
        assert!(p.set(&key, "3F-A12"));
        assert_eq!(p.get(&key), "3F-A12");
        // 未知 key 不 panic，读回空
        assert_eq!(p.get("nope"), "");
        assert!(!p.set("nope", "x"), "非 x_ 前缀的未知 key 不该被静默接受");
    }

    #[test]
    fn values_are_trimmed_on_write() {
        let mut p = Person::new(1, "张三");
        p.set(K_PHONE, "  13800002210  ");
        assert_eq!(p.phone, "13800002210");
    }

    #[test]
    fn owner_matching_is_by_trimmed_name_only() {
        let p = Person::new(1, "张三".into());
        assert!(matches_owner(&p, "张三"));
        assert!(matches_owner(&p, "  张三 "));
        assert!(!matches_owner(&p, ""), "空负责人是「我自己」，不该匹配到任何档案");
        assert!(!matches_owner(&p, "李四"));
    }

    #[test]
    fn default_fields_have_unique_keys_and_exactly_two_secrets() {
        let f = default_fields();
        let mut keys: Vec<&str> = f.iter().map(|x| x.key.as_str()).collect();
        let n = keys.len();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), n, "内置列 key 不能重复");
        assert_eq!(f.iter().filter(|x| x.kind == FieldKind::Secret).count(), 2);
        assert!(f.iter().all(|x| x.builtin));
    }

    #[test]
    fn every_builtin_key_is_readable_and_writable() {
        // 新增内置列时最容易忘的就是「加了 PersonField 但没接 Person::get/set」，
        // 表现是那列永远显示空、填了也不保存。这条把每个 key 都过一遍。
        let mut p = Person::new(1, "张三");
        for f in default_fields() {
            if f.key == K_NAME {
                assert!(!p.set(&f.key, "v"), "姓名应拒绝直接写");
                continue;
            }
            assert!(p.set(&f.key, "v"), "{} 写不进去", f.key);
            assert_eq!(p.get(&f.key), "v", "{} 写进去读不出来", f.key);
        }
    }

    #[test]
    fn filled_count_reports_the_collateral_damage() {
        let mut f = default_fields();
        let key = format!("{EXTRA_PREFIX}seat");
        f.push(PersonField { key: key.clone(), label: "工位".into(), kind: FieldKind::Text, options: vec![], builtin: false });
        let mut ps = persons();
        ps[0].extra.insert(key.clone(), "3F".into());
        assert_eq!(filled_count(&ps, &key), 1, "删列前要知道会清掉几条");
    }

    #[test]
    fn person_serialises_with_defaults() {
        // 老文件没有这些字段，serde(default) 要能兜住，否则读文件直接失败。
        let json = r#"{"id":7,"name":"王五"}"#;
        let p: Person = serde_json::from_str(json).expect("最小对象必须能读");
        assert_eq!(p.id, 7);
        assert!(p.phone.is_empty() && p.extra.is_empty());
    }
}
