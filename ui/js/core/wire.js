// The model's streamed events, whichever wire they came over: shared by /debug and the chatter box.

// Pull the human-readable deltas out of one raw event, whichever wire it is.
export function extract(data) {
  let v;
  try {
    v = JSON.parse(data);
  } catch {
    return [];
  }
  const out = [];
  const add = (kind, key, text, name) => out.push({ kind, key, text, name });
  const t = v.type || "";
  if (t === "content_block_start" && v.content_block?.type === "tool_use") {
    add("tool", "a" + v.index, "", v.content_block.name);
  } else if (t === "content_block_delta") {
    const d = v.delta || {};
    if (d.type === "text_delta") add("text", "a" + v.index, d.text);
    else if (d.type === "thinking_delta") add("thinking", "a" + v.index, d.thinking);
    else if (d.type === "input_json_delta") add("tool", "a" + v.index, d.partial_json);
  } else if (t === "response.output_text.delta") {
    add("text", "r" + (v.item_id || ""), v.delta);
  } else if (/^response\.reasoning.*\.delta$/.test(t)) {
    add("thinking", "r" + (v.item_id || ""), v.delta);
  } else if (t === "response.function_call_arguments.delta") {
    add("tool", "r" + (v.item_id || ""), v.delta);
  } else if (t === "response.output_item.added" && v.item?.type === "function_call") {
    add("tool", "r" + (v.item.id || ""), "", v.item.name);
  } else if (v.choices) {
    const c = v.choices[0] || {};
    const d = c.delta || c.message || {};
    if (d.content) add("text", "o", d.content);
    const think = d.reasoning_content || d.reasoning;
    if (think) add("thinking", "o", think);
    for (const tc of d.tool_calls || []) {
      add("tool", "o" + (tc.index ?? 0), tc.function?.arguments || "", tc.function?.name);
    }
  }
  return out;
}
