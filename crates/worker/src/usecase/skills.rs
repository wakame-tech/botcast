//! 台本生成のエージェントに読ませる skill（[`agent_kit::skills`]）。
//!
//! 既定は worker に埋め込んだ最小の skill（`crates/worker/skills/<name>/SKILL.md`）。
//! 番組ごとの差し替え（GitHub・Artifacts など）は後の段で足す（#195）

pub(crate) use agent_kit::skills::*;

/// 組み込みの skill の SKILL.md
const BUILTIN_SKILL_MDS: &[&str] = &[
    include_str!("../../skills/script-writing/SKILL.md"),
    include_str!("../../skills/using-sources/SKILL.md"),
];

/// 組み込みの skill の組
pub(crate) fn builtin_skills() -> SkillSet {
    let skills = BUILTIN_SKILL_MDS
        .iter()
        .map(|md| Skill::parse(md).expect("built-in SKILL.md is valid"))
        .collect();
    SkillSet::new(skills).expect("built-in skills are within the limits")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_skills_parse() {
        let set = builtin_skills();
        assert_eq!(
            set.names().collect::<Vec<_>>(),
            vec!["script-writing", "using-sources"]
        );
        assert!(set.system_prompt().contains("- script-writing: "));
    }
}
