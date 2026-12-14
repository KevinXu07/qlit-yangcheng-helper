//! 提示词模板。
//!
//! 与旧版的关键差异：模板必须包含用户真实素材占位符，并明确禁止虚构。
//! 旧版“请生成一份养成教育记录”的模板会被升级：自动追加素材块与真实性约束。

/// 系统提示：只润色用户素材，禁止虚构。
pub const AI_SYSTEM_PROMPT: &str =
    "你是中文写作润色助手。你只能基于用户提供的真实素材进行改写与润色，\
绝不能添加素材中不存在的事件、人物、地点、时间、成果或感受。\
输出第一人称、自然连贯的中文。\
禁止输出思考过程、<think>标签、字数说明、改写说明或任何元评论。\
只输出用户要求的 JSON 对象。";

const LEGACY_PLACEHOLDER_EXAMPLE: &str = "严格只输出 JSON：{\"XWJL\":\"...\",\"ZJFS\":\"...\"}";

const FULL_EXAMPLE: &str = "严格只输出 JSON：{\"XWJL\":\"（根据素材整理的行为记录）\",\"ZJFS\":\"（根据素材整理的总结反思）\"}，不能输出省略号、占位符或说明文字。";

const MATERIAL_BLOCK: &str = "\n\n【我的真实活动素材】\n{material}\n\n【我的反思素材】\n{reflection}\n\n真实性要求：只能使用上述素材中的事实；可以调整语序、补充过渡句，但不得添加素材中没有的事件、人物、地点、时间或成果。";

pub fn default_prompt_template() -> String {
    concat!(
        "下面是我真实经历的活动素材，请据此整理一份养成教育记录。\n",
        "主题：{category}\n",
        "日期：{rq}\n",
        "语言风格：{style}\n",
        "\n【我的真实活动素材】\n{material}\n",
        "\n【我的反思素材】\n{reflection}\n",
        "\n请输出两段中文：\n",
        "1. 行为记录（{xwjl_min}-{xwjl_max} 字，第一人称，只描述素材中的事实，可润色语言）；\n",
        "2. 总结反思（{zjfs_min}-{zjfs_max} 字，第一人称，基于素材总结收获与不足）。\n",
        "真实性要求：不得添加素材中没有的事件、人物、地点、时间或成果；素材不足时宁可写得简略，也不要编造。\n",
        "严格只输出 JSON，对应字段必须是完整中文内容，不能输出省略号、占位符或说明文字。\n",
        "输出格式示例：{\"XWJL\":\"今天我在课堂和宿舍里主动整理学习资料，并帮助同学完成值日。\",\"ZJFS\":\"我意识到坚持从小事做起更能体现良好习惯，后续还要继续保持主动性。\"}"
    )
    .to_string()
}

/// 规范化模板：确保包含素材占位符与真实性约束。
pub fn sanitize_prompt_template(template: &str) -> String {
    let text = template.trim();
    if text.is_empty() {
        return default_prompt_template();
    }
    let mut upgraded = text.replace(LEGACY_PLACEHOLDER_EXAMPLE, FULL_EXAMPLE);
    if !upgraded.contains("{material}") {
        upgraded.push_str(MATERIAL_BLOCK);
    }
    if !upgraded.contains("不得添加") && !upgraded.contains("不要编造") {
        upgraded.push_str("\n真实性要求：不得添加素材中没有的事件、人物、地点、时间或成果。");
    }
    upgraded
}

/// 渲染提示词：顺序 replace，避免模板中的 JSON 花括号被当作格式占位符。
#[allow(clippy::too_many_arguments)]
pub fn render_prompt(
    template: &str,
    category: &str,
    rq: &str,
    style: &str,
    material: &str,
    reflection: &str,
    xwjl_min: u32,
    xwjl_max: u32,
    zjfs_min: u32,
    zjfs_max: u32,
) -> String {
    template
        .replace("{category}", category)
        .replace("{rq}", rq)
        .replace("{style}", style)
        .replace("{material}", material)
        .replace("{reflection}", reflection)
        .replace("{xwjl_min}", &xwjl_min.to_string())
        .replace("{xwjl_max}", &xwjl_max.to_string())
        .replace("{zjfs_min}", &zjfs_min.to_string())
        .replace("{zjfs_max}", &zjfs_max.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_template_contains_material_and_constraints() {
        let template = default_prompt_template();
        assert!(template.contains("{material}"));
        assert!(template.contains("{reflection}"));
        assert!(template.contains("不得添加"));
    }

    #[test]
    fn legacy_template_is_upgraded_with_material_block() {
        let legacy = "请为大学生填写一份养成教育记录，主题是「{category}」，日期 {rq}。严格只输出 JSON：{\"XWJL\":\"...\",\"ZJFS\":\"...\"}";
        let out = sanitize_prompt_template(legacy);
        assert!(out.contains("{material}"));
        assert!(out.contains("不得添加"));
        assert!(!out.contains("\\\"...\\\""));
    }

    #[test]
    fn sanitize_empty_returns_default() {
        assert_eq!(sanitize_prompt_template(""), default_prompt_template());
    }

    #[test]
    fn sanitize_preserves_custom_template_with_material() {
        let custom = "自定义 {category} {material}，不得添加虚构内容";
        assert_eq!(sanitize_prompt_template(custom), custom);
    }

    #[test]
    fn render_substitutes_all_variables() {
        let out = render_prompt(
            &default_prompt_template(),
            "爱党爱国",
            "2026-06-01",
            "正式",
            "参加了主题党日活动",
            "对党史有了更深理解",
            150,
            250,
            120,
            200,
        );
        assert!(out.contains("爱党爱国"));
        assert!(out.contains("2026-06-01"));
        assert!(out.contains("参加了主题党日活动"));
        assert!(out.contains("对党史有了更深理解"));
        assert!(out.contains("150-250 字"));
        assert!(!out.contains("{material}"));
    }

    #[test]
    fn render_tolerates_literal_json_braces() {
        let template = "输出 {\"XWJL\":\"x\"} 关于 {category}";
        let out = render_prompt(template, "诚实守信", "", "", "", "", 0, 0, 0, 0);
        assert!(out.contains("{\"XWJL\":\"x\"}"));
        assert!(out.contains("诚实守信"));
    }
}
