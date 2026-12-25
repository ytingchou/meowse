//! v0.24.0 回歸：JS fx 閘門（assets/js/01-effects.js）本體不得自我遞迴。
//! Phase5 codemod 把閘門內的原始 DOM 呼叫也改寫成閘門函式本身
//! （setHtml 呼叫 setHtml…），字串型測試抓不到、真瀏覽器一開就爆。
//! 糾正先變檢查：閘門區段必須含原始 DOM API，且不得出現自我呼叫。

#[test]
fn fx_gate_bodies_use_raw_dom_not_self_recursion() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let src = std::fs::read_to_string(root.join("assets/js/01-effects.js")).unwrap();
    let gate = src
        .split("/*fx-gate-start")
        .nth(1)
        .and_then(|s| s.split("/*fx-gate-end*/").next())
        .expect("01-effects.js 應有 fx-gate 區段");
    // 原始 DOM / 瀏覽器 API 只准出現在閘門內，且必須真的在
    for needle in [
        "el.innerHTML=html",
        "el.innerHTML+=html",
        "el.insertAdjacentHTML(pos,html)",
        "el.appendChild(child)",
        "el.replaceChildren(...kids)",
        "el.addEventListener(ev,fn,opt)",
        "el.removeEventListener(ev,fn,opt)",
        "document.title=t",
        "location.href=url",
        "win.location.href=url",
    ] {
        assert!(gate.contains(needle), "fx 閘門缺原始呼叫：{}", needle);
    }
    // 閘門函式不得呼叫自己（codemod 自我改寫的形狀）
    for name in [
        "setHtml",
        "addHtml",
        "getHtml",
        "insertHtml",
        "appendTo",
        "replaceKids",
        "fxOn",
        "fxOff",
        "setTitle",
        "navigate",
        "setWinHref",
    ] {
        let def = gate
            .lines()
            .find(|l| l.starts_with(&format!("const {}=", name)))
            .unwrap_or_else(|| panic!("fx 閘門缺定義：{}", name));
        let body = def.splitn(2, "=>").nth(1).unwrap_or("");
        assert!(
            !body.contains(&format!("{}(", name)),
            "fx 閘門 {} 自我遞迴：{}",
            name,
            def
        );
    }
}
