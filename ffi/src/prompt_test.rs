//! `/prompt-test` (administrators), as the desktop's Model > Test…
//! (`src-tauri/src/commands/prompt_test.rs`): one request under a system prompt
//! sent whole and composed by the prompt clarifier, each built as a first
//! request would be (nothing on screen) and sent once. The comparison and the
//! report are `tinker_core::prompt_test`'s; here each side's prompt is built
//! the way `Conversation::send` builds a request's.

use crate::conversation::{marker_values, offered, prompt_parts, TurnRequest};
use crate::{failed, model::ready_client, CoreError, ModelSettings};
use std::path::PathBuf;
use std::time::Instant;
use tinker_core::{
    blocks::Part,
    clarify::{self, Clarifier},
    compose, guide,
    llm::Client,
    markers, prompt,
    prompt_test::{self as test, ms, Side, WAIT},
    prompts::{for_screen, Library, OPENUI_ID, SCHOLAR_ID},
    tools::{GET_DESIGN_SYSTEM, RENDER_OPENUI, SET_CITATIONS},
};

/// Makes the app a side showed into a page that stands on its own (the app's
/// widget runtime around it: `Runtime.standalone` on iOS).
#[uniffi::export(callback_interface)]
pub trait PageMaker: Send + Sync {
    fn standalone(&self, html: String) -> String;
}

/// The report page and its one-line summary.
#[derive(uniffi::Record)]
pub struct PromptTestReport {
    pub html: String,
    pub summary: String,
}

/// Run the test of `request.text` under the system prompt `prompt_id`, the two
/// sides at the same time (`parallel`) or one after the other. `request` is
/// the one the app would send (its tools, connectors, design system, clarifier).
#[uniffi::export(async_runtime = "tokio")]
pub async fn prompt_test(
    settings: ModelSettings,
    request: TurnRequest,
    prompt_id: String,
    parallel: bool,
    pages: Box<dyn PageMaker>,
) -> Result<PromptTestReport, CoreError> {
    let text = request.text.trim().to_string();
    if text.is_empty() {
        return Err(failed("Write the request to test."));
    }
    let lib = Library::at(PathBuf::from(&request.prompts_folder));
    if lib.parts(&prompt_id).is_none() && lib.name(&prompt_id).is_none() {
        return Err(failed(format!(
            "There is no system prompt \"{prompt_id}\"."
        )));
    }
    let client = ready_client(&settings, None)?;
    let clarifier = request.clarifier.as_deref().map(|c| c.inner());
    let standalone = |html: &str| pages.standalone(html.to_string());
    let page: &(dyn Fn(&str) -> String + Sync) = &standalone;
    let ctx = Context {
        request: &request,
        lib: &lib,
        client: &client,
        clarifier,
        text: &text,
        page,
    };
    let (manual, auto) = if parallel {
        tokio::join!(side(&ctx, &prompt_id, false), side(&ctx, &prompt_id, true))
    } else {
        let manual = side(&ctx, &prompt_id, false).await;
        (manual, side(&ctx, &prompt_id, true).await)
    };
    let name = lib.name(&prompt_id).unwrap_or_else(|| prompt_id.clone());
    let (html, summary) = test::report(
        &test::Report {
            request: &text,
            prompt: &name,
            client: &client,
            clarifier: clarifier.map(Clarifier::model),
            parallel,
        },
        manual,
        auto,
    );
    Ok(PromptTestReport { html, summary })
}

struct Context<'a> {
    request: &'a TurnRequest,
    lib: &'a Library,
    client: &'a Client,
    clarifier: Option<&'a Clarifier>,
    text: &'a str,
    page: &'a (dyn Fn(&str) -> String + Sync),
}

/// Build one side's prompt as a first request would, then send it.
async fn side(ctx: &Context<'_>, id: &str, auto: bool) -> Side {
    let start = Instant::now();
    let request = ctx.request;
    let http = crate::model::http();
    let base = for_screen(id.to_string(), false);
    let mut out = Side::new(auto);
    let (mut specs, environment, built) = if auto {
        let (mut specs, environment) = offered(request, true, true, false);
        let pool = compose::pool_of(ctx.lib, false);
        let texts: Vec<&str> = pool.parts.iter().map(Part::text).collect();
        let tools: Vec<(&str, &str)> = specs.iter().map(|s| (s.name, s.description)).collect();
        let c = compose::compose(
            ctx.clarifier,
            &http,
            &texts,
            &tools,
            &compose::Request {
                text: ctx.text,
                lang: &request.language,
                earlier: &[],
                called: &[],
                keep: &[],
                extra: &[SET_CITATIONS, RENDER_OPENUI],
                windows: false,
                manual: &pool.manual,
            },
            WAIT,
        )
        .await;
        specs.retain(|s| !c.dropped.iter().any(|d| d == s.name));
        out.prompt = "composed from every prompt".to_string();
        out.decisions = c.decisions;
        (specs, environment, c.built)
    } else {
        let (mut specs, environment) =
            offered(request, base == SCHOLAR_ID, base == OPENUI_ID, false);
        // One tool shows the app: OpenUI's with the OpenUI prompt.
        tinker_core::tools::one_to_show(&mut specs, base == OPENUI_ID);
        let names: Vec<&str> = specs.iter().map(|s| s.name).collect();
        let dropped = clarify::pick_tools(
            ctx.clarifier,
            &http,
            &names,
            &[],
            ctx.text,
            &request.language,
            WAIT,
        )
        .await;
        specs.retain(|s| !dropped.iter().any(|d| d == s.name));
        let parts = prompt_parts(ctx.lib, &base);
        let texts: Vec<&str> = parts.iter().map(Part::text).collect();
        let built = if dropped.is_empty() {
            guide::whole_parts(&texts, false)
        } else {
            let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
            guide::whole_parts_offered(&texts, &offered, false)
        };
        out.prompt = ctx.lib.name(&base).unwrap_or(base.clone());
        (specs, environment, built)
    };
    let offered: Vec<&str> = specs.iter().map(|s| s.name).collect();
    let values = marker_values(&request.device, &ctx.client.model, &request.folders)
        .into_iter()
        .map(|(name, value)| match name {
            "window_count" => (name, "0".to_string()),
            "language" => (name, markers::language_name(&request.language)),
            "theme" if !request.theme.trim().is_empty() => (name, request.theme.clone()),
            "tools" if !offered.is_empty() => (name, offered.join(", ")),
            _ => (name, value),
        })
        .collect::<Vec<_>>();
    let mut system = prompt::compose(
        &markers::fill(&built.text, &values),
        &environment,
        &request.theme,
        &request.language,
    );
    // As a request: the design system goes in whole when its tool is offered.
    if offered.contains(&GET_DESIGN_SYSTEM) {
        system.push_str(&request.design);
    }
    // The sections left out because none of their tools is offered are not
    // told apart here: the report lists the ones kept.
    out.sections = built.sections;
    out.prompt_ms = ms(start.elapsed());
    out.set_tools(&mut specs);
    test::call(ctx.client, &system, &specs, ctx.text, &mut out, ctx.page).await;
    out.system = system;
    out.total_ms = ms(start.elapsed());
    out
}
