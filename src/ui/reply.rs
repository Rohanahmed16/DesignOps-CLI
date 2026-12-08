//! Placeholder replies. No model is connected yet — this keeps the chat
//! feeling alive until the agent loop lands.

pub fn generate(prompt: &str) -> String {
    let p = prompt.trim().to_lowercase();

    if p.contains("help") || p.contains("what can you do") || p.contains("feature") {
        return "I'm a UI-only preview right now — no model connected yet. What already works: \
the chat window with scrollback history, the DesignOps startup logo, \
input editing with history (up/down), and slash commands. \
Next milestone: wire up an LLM so I can actually build things with you."
            .into();
    }

    if p.contains("design") || p.contains("figma") || p.contains("ui") || p.contains("code") {
        return "Design-to-code is the whole point of DesignOps CLI. Once the agent loop is \
connected I'll turn specs and designs into working interfaces. For now I can only \
show you this chat window — but it does have a nice logo."
            .into();
    }

    "Hey! DesignOps CLI is up — the chat window and logo are done, but I don't have a \
brain connected yet. Try /help to see what works so far."
        .into()
}
