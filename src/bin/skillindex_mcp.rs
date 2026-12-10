use rmcp::{
    handler::server::wrapper::Parameters, schemars, tool, tool_router, ServiceExt, transport::stdio,
};
use serde::Deserialize;

/// Bibliotecario de skills: detecta el stack y sugiere/instala skills del
/// registry embebido. Transporte stdio; el router sirve también por HTTP.
#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct DetectStackParams {
    /// Directorio del proyecto (default: cwd del server).
    project_dir: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct SearchSkillsParams {
    query: String,
    /// Máximo de resultados (default 10, tope 50).
    limit: Option<u8>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct GetSkillParams {
    name: String,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
struct InstallSkillsParams {
    /// Paths de skill estilo `owner/repo/<skill>` (ver `search_skills`).
    skills: Vec<String>,
    /// Agentes destino (`cursor`, `claude-code`, …; default: autodetect).
    agents: Option<Vec<String>>,
    /// Dir final de skills (default: carpetas de cada agente).
    dest_dir: Option<String>,
    /// Directorio del proyecto (default: cwd del server).
    project_dir: Option<String>,
}

fn detect_stack_impl(project_dir: Option<&str>) -> String {
    let dir: std::path::PathBuf = project_dir
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
        });
    let detected_result: skillindex::detect::DetectResult =
        skillindex::detect::detect_technologies(&dir);
    let (regular_combos, _) =
        skillindex::detect::partition_combos(detected_result.combos);
    serde_json::json!({
        "detected": detected_result.detected.iter().map(|t| serde_json::json!({
            "id": t.id, "name": t.name, "skills": t.skills,
        })).collect::<Vec<_>>(),
        "combos": regular_combos.iter().map(|c| serde_json::json!({
            "id": c.id, "name": c.name,
        })).collect::<Vec<_>>(),
        "frontend": detected_result.is_frontend,
    })
    .to_string()
}

fn search_skills_impl(query: &str, limit: usize) -> String {
    let q: String = query.trim().to_lowercase();
    if q.is_empty() {
        return "[]".to_string();
    }
    let Some(registry) = skillindex::registry::load_registry() else {
        return r#"{"error":"registry no disponible"}"#.to_string();
    };
    let limit: usize = limit.clamp(1, 50);
    let mut hits: Vec<(u8, &String)> = Vec::new();
    for (name, entry) in &registry.skills {
        let score: Option<u8> = if name.to_lowercase().contains(&q) {
            Some(0)
        } else if entry.skill_path.to_lowercase().contains(&q) {
            Some(1)
        } else if entry.review.summary.to_lowercase().contains(&q) {
            Some(2)
        } else {
            None
        };
        if let Some(s) = score {
            hits.push((s, name));
        }
    }
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(a.1.cmp(b.1)));
    let items: Vec<serde_json::Value> = hits
        .into_iter()
        .take(limit)
        .map(|(_, name)| {
            let entry = &registry.skills[name];
            let check = skillindex::registry::security_check_for_entry(name, entry);
            serde_json::json!({
                "name": name,
                "source": entry.source,
                "review_status": entry.review.status,
                "summary": entry.review.summary,
                "security_status": check.status,
            })
        })
        .collect();
    serde_json::Value::Array(items).to_string()
}

fn get_skill_impl(name: &str) -> String {
    let Some(registry) = skillindex::registry::load_registry() else {
        return r#"{"error":"registry no disponible"}"#.to_string();
    };
    let Some(entry) = registry.skills.get(name) else {
        return serde_json::json!({"error": format!("skill '{name}' no encontrada")})
            .to_string();
    };
    let check = skillindex::registry::security_check_for_entry(name, entry);
    serde_json::json!({
        "name": name,
        "source": entry.source,
        "skill_path": entry.skill_path,
        "commit_sha": entry.commit_sha,
        "files": entry.files,
        "review": {"status": entry.review.status, "summary": entry.review.summary, "flags": entry.review.flags},
        "security": {"status": check.status, "summary": check.summary, "findings": check.findings},
    })
    .to_string()
}

async fn install_skills_impl(params: InstallSkillsParams) -> String {
    let project: std::path::PathBuf = params
        .project_dir
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."))
        });
    let agents: Vec<String> = match params.agents {
        Some(a) if !a.is_empty() => a,
        _ => vec!["universal".to_string()],
    };
    let opts: skillindex::installer::InstallOptions =
        skillindex::installer::InstallOptions {
            project_dir: Some(project.clone()),
            dest_dir: params.dest_dir.map(std::path::PathBuf::from),
            ..Default::default()
        };
    let client: reqwest::Client = reqwest::Client::builder()
        .user_agent("skillindex-mcp")
        .build()
        .unwrap_or_else(|_| reqwest::Client::new());
    let mut installed: u32 = 0;
    let mut failed: u32 = 0;
    let mut details: Vec<serde_json::Value> = Vec::new();
    for skill in &params.skills {
        let res: skillindex::installer::InstallResult =
            skillindex::installer::install_skill_with_client(skill, &agents, &opts, &client).await;
        if res.success {
            installed += 1;
        } else {
            failed += 1;
        }
        details.push(serde_json::json!({
            "skill": skill, "ok": res.success, "output": res.output,
        }));
    }
    serde_json::json!({"installed": installed, "failed": failed, "details": details}).to_string()
}

#[derive(Clone, Default)]
struct Librarian;

#[tool_router(server_handler)]
impl Librarian {
    #[tool(description = "Detecta tecnologías del proyecto y lista skills aplicables")]
    fn detect_stack(&self, Parameters(p): Parameters<DetectStackParams>) -> String {
        detect_stack_impl(p.project_dir.as_deref())
    }

    #[tool(description = "Busca skills del registry por nombre, repo o contenido")]
    fn search_skills(&self, Parameters(p): Parameters<SearchSkillsParams>) -> String {
        search_skills_impl(&p.query, p.limit.unwrap_or(10) as usize)
    }

    #[tool(description = "Detalle de una skill: archivos, revisión y seguridad")]
    fn get_skill(&self, Parameters(p): Parameters<GetSkillParams>) -> String {
        get_skill_impl(&p.name)
    }

    #[tool(description = "Instala skills en el proyecto (usa snapshot offline si existe)")]
    async fn install_skills(&self, Parameters(p): Parameters<InstallSkillsParams>) -> String {
        install_skills_impl(p).await
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let service = Librarian.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detect_empty_dir_returns_empty_list() {
        let tmp: tempfile::TempDir = tempfile::tempdir().unwrap();
        let out: String =
            detect_stack_impl(Some(tmp.path().to_str().unwrap()));
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["detected"], serde_json::json!([]));
    }

    #[test]
    fn search_finds_known_skill() {
        let out: String = search_skills_impl("tdd", 5);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        let names: Vec<&str> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"tdd"), "esperaba tdd en {names:?}");
    }

    #[test]
    fn search_empty_query_returns_empty() {
        let out: String = search_skills_impl("", 5);
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v, serde_json::json!([]));
    }

    #[test]
    fn get_skill_unknown_reports_error() {
        let out: String = get_skill_impl("no-existe-esta-skill");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert!(v.get("error").is_some(), "esperaba error en {v}");
    }

    #[test]
    fn get_skill_known_exposes_review() {
        let out: String = get_skill_impl("tdd");
        let v: serde_json::Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["name"], serde_json::json!("tdd"));
        assert!(v.get("review").is_some() || v.get("review_status").is_some(), "sin revisión en {v}");
    }
}
