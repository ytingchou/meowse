// Phase3 拆分：自 src/browser.rs 機械搬移，行為不變。
#[allow(unused_imports)]
use super::*;


impl BrowserManager {

    /// 瀏覽器狀態/分頁/導航動作（Phase2 自 action_inner 抽出，arm 本體逐字搬移）
    pub(super) fn action_tabs(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        if let Some(v) = self.action_tabs_a(action, params, source)? { return Ok(Some(v)); }
        if let Some(v) = self.action_tabs_b(action, params, source)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：action_tabs 分組 1/2（arm 逐字搬移，順序不變）
    fn action_tabs_a(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "status" => browser_result(Ok(self.status_json())),
            "start" => browser_result(self.start(params["headless"].as_bool(), source)),
            "stop" | "close_browser" => browser_result(self.stop(source)),
            "tabs" => browser_result({
                let port = self.ensure_running(source)?;
                Ok(json!({"ok": true, "tabs": self.list_tabs(port)?,
                          "activityDetail": "列出分頁"}))
            }),
            "new_tab" => browser_result({
                let port = self.ensure_running(source)?;
                let url = params["url"].as_str().unwrap_or("about:blank");
                let t = self.new_tab_raw(port, url)?;
                Ok(json!({"ok": true, "tab": {"id": t["id"], "title": t["title"], "url": t["url"]},
                          "activityDetail": format!("開新分頁 {}", url_for_log(url))}))
            }),
            "close_tab" | "close" => browser_result({
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let id = target["id"].as_str().unwrap_or("").to_string();
                let url = target["url"].as_str().unwrap_or("").to_string();
                cdp_http(port, "GET", &format!("/json/close/{}", id))?;
                let mut inner = self.inner.lock_recover();
                if inner.active_tab == id {
                    inner.active_tab.clear();
                }
                Ok(json!({"ok": true, "closedTab": id,
                          "activityDetail": format!("關閉分頁 {}", url_for_log(&url))}))
            }),
            "activate_tab" => browser_result({
                let port = self.ensure_running(source)?;
                let id = params["tabId"].as_str().unwrap_or("");
                if id.is_empty() {
                    return Err(BrowserError::bad_request("需要 tabId".into()));
                }
                cdp_http(port, "GET", &format!("/json/activate/{}", id))?;
                self.inner.lock_recover().active_tab = id.to_string();
                Ok(json!({"ok": true, "activeTab": id, "activityDetail": "切換分頁"}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：action_tabs 分組 2/2（arm 逐字搬移，順序不變）
    fn action_tabs_b(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "open" | "navigate" => browser_result({
                let url = params["url"].as_str().unwrap_or("").trim().to_string();
                if url.is_empty() {
                    return Err(BrowserError::bad_request("需要 url".into()));
                }
                let url = normalize_url(&url);
                let port = self.ensure_running(source)?;
                self.set_download_behavior(port);
                let target = if params["newTab"].as_bool().unwrap_or(false) {
                    self.new_tab_raw(port, "about:blank")?
                } else {
                    self.target(port, params["tabId"].as_str())?
                };
                let mut cdp = self.connect_target(&target)?;
                self.page_download_behavior(&mut cdp);
                let nav = cdp.call("Page.navigate", json!({"url": url}), Duration::from_secs(30))?;
                if let Some(err_text) = nav["errorText"].as_str().filter(|s| !s.is_empty()) {
                    return Err(BrowserError::new(
                        "navigation_failed",
                        format!("導航失敗：{}（{}）", err_text, url_for_log(&url)),
                        "檢查網址是否正確、公司內網是否連得到該站；需要 VPN/內網權限的站先確認網路。",
                    ));
                }
                let loaded = cdp.wait_load(Duration::from_secs(20));
                let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
                self.save_console(&cdp);
                let mut out = json!({
                    "ok": true, "url": info["url"], "title": info["title"],
                    "loaded": loaded, "hasPassword": info["hasPassword"],
                    "isCheckout": info["isCheckout"],
                    "activityDetail": format!("導航到 {}", url_for_log(&url)),
                });
                if info["hasPassword"].as_bool().unwrap_or(false) {
                    out["takeoverHint"] = json!("此頁有密碼欄位（登入頁）：agent 不輸入密碼。需要登入時請使用者在可見視窗接管輸入，完成後再 extract。");
                }
                if info["isCheckout"].as_bool().unwrap_or(false) {
                    out["takeoverHint"] = json!("此頁看起來是結帳/付款頁：agent 停下不操作，請使用者接管完成付款。");
                }
                if !loaded {
                    out["warning"] = json!("頁面 20 秒內未完全載入（可能還在載入或被擋）；先 extract/screenshot 看現況。");
                }
                Ok(out)
            }),
            _ => Ok(None),
        }
    }


    /// 瀏覽器 extract/screenshot 動作（Phase2 自 action_inner 抽出，arm 本體逐字搬移）
    pub(super) fn action_page(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        if let Some(v) = self.action_page_a(action, params, source)? { return Ok(Some(v)); }
        if let Some(v) = self.action_page_b(action, params, source)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：action_page 分組 1/2（arm 逐字搬移，順序不變）
    fn action_page_a(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "extract" => browser_result({
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                let js = EXTRACT_JS.replace("__CHECKOUT__", CHECKOUT_JS);
                let mut v = cdp.eval_json(&js, Duration::from_secs(15))?;
                self.save_console(&cdp);
                v["ok"] = json!(true);
                v["console"] = json!(cdp.console);
                v["activityDetail"] = json!(format!(
                    "擷取頁面文字 {}",
                    url_for_log(v["url"].as_str().unwrap_or(""))
                ));
                Ok(v)
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：action_page 分組 2/2（arm 逐字搬移，順序不變）
    fn action_page_b(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "screenshot" => browser_result({
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                let full = params["fullPage"].as_bool().unwrap_or(false);
                // 可指定 viewport 尺寸（UI 截圖/響應式檢查用）
                let (w, h) = (params["width"].as_i64(), params["height"].as_i64());
                if let (Some(w), Some(h)) = (w, h) {
                    let _ = cdp.call(
                        "Emulation.setDeviceMetricsOverride",
                        json!({"width": w, "height": h, "deviceScaleFactor": 1, "mobile": false}),
                        Duration::from_secs(5),
                    );
                    effects::pause(Duration::from_millis(400));
                }
                let r = cdp.call(
                    "Page.captureScreenshot",
                    json!({"format": "png", "captureBeyondViewport": full, "fromSurface": true}),
                    Duration::from_secs(25),
                )?;
                if w.is_some() && h.is_some() {
                    let _ = cdp.call(
                        "Emulation.clearDeviceMetricsOverride",
                        json!({}),
                        Duration::from_secs(5),
                    );
                }
                let data = r["data"].as_str().unwrap_or("");
                let png = base64_decode(data)
                    .map_err(|e| BrowserError::crashed(format!("截圖資料解碼失敗：{}", e)))?;
                if png.len() < 8 || &png[..8] != b"\x89PNG\r\n\x1a\n" {
                    return Err(BrowserError::crashed("截圖回傳不是 PNG".into()));
                }
                let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
                self.save_console(&cdp);
                let dir = self.home.join("workspace/library");
                effects::ensure_dir_all(&dir).ok();
                let name = format!("browser-screenshot-{}.png", util::now_ms());
                let path = dir.join(&name);
                effects::write_bytes(&path, &png)
                    .map_err(|e| BrowserError::crashed(format!("截圖存檔失敗：{}", e)))?;
                Ok(json!({
                    "ok": true, "path": path.display().to_string(),
                    "libraryPath": format!("workspace/library/{}", name),
                    "bytes": png.len(), "url": info["url"], "title": info["title"],
                    "note": "截圖已存 Library；agent 看不到圖片內容，請引用 extract 的實際文字，不要捏造畫面。",
                    "activityDetail": format!("截圖 {}（{} bytes）", name, png.len()),
                }))
            }),
            _ => Ok(None),
        }
    }


    /// 瀏覽器 click/type/select 動作（Phase2 自 action_inner 抽出，arm 本體逐字搬移）
    pub(super) fn action_input(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        if let Some(v) = self.action_input_a(action, params, source)? { return Ok(Some(v)); }
        if let Some(v) = self.action_input_b(action, params, source)? { return Ok(Some(v)); }
        if let Some(v) = self.action_input_c(action, params, source)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：action_input 分組 1/3（arm 逐字搬移，順序不變）
    fn action_input_a(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "click" => browser_result({
                let selector = params["selector"].as_str().unwrap_or("").to_string();
                let text = params["text"].as_str().unwrap_or("").to_string();
                if selector.is_empty() && text.is_empty() {
                    return Err(BrowserError::bad_request("click 需要 selector 或 text".into()));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.page_download_behavior(&mut cdp);
                self.guard_checkout(&mut cdp, "click")?;
                let js = format!(
                    r#"(function(){{ {checkout}
                      var el=null;
                      var sel={sel}, txt={txt};
                      if(sel) el=document.querySelector(sel);
                      if(!el&&txt){{
                        var cands=[].slice.call(document.querySelectorAll('a,button,[role="button"],input[type="submit"],input[type="button"]'));
                        el=cands.find(function(e){{return ((e.innerText||e.value||'')+'').trim()===txt}})
                          ||cands.find(function(e){{return ((e.innerText||e.value||'')+'').indexOf(txt)>=0}});
                      }}
                      if(!el) return JSON.stringify({{ok:false,error:'找不到元素（selector/text 都沒命中）'}});
                      if(__meowseSensitive(el)) return JSON.stringify({{ok:false,needsTakeover:true,error:'目標是密碼/信用卡/驗證碼欄位'}});
                      el.scrollIntoView({{block:'center'}});
                      var label=((el.innerText||el.value||el.tagName)+'') .trim().slice(0,80);
                      el.click();
                      return JSON.stringify({{ok:true,tag:el.tagName.toLowerCase(),text:label,url:location.href}});
                    }})()"#,
                    checkout = CHECKOUT_JS,
                    sel = serde_json::to_string(&selector).unwrap(),
                    txt = serde_json::to_string(&text).unwrap(),
                );
                let v = cdp.eval_json(&js, Duration::from_secs(10))?;
                self.check_takeover(&v)?;
                if v["ok"].as_bool() != Some(true) {
                    return Err(BrowserError::bad_request(
                        v["error"].as_str().unwrap_or("click 失敗").to_string(),
                    ));
                }
                // click 可能觸發導航，等一下再回報新 URL
                effects::pause(Duration::from_millis(600));
                let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
                self.save_console(&cdp);
                Ok(json!({"ok": true, "clicked": v["text"], "tag": v["tag"],
                          "url": info["url"], "title": info["title"],
                          "hasPassword": info["hasPassword"], "isCheckout": info["isCheckout"],
                          "activityDetail": format!("點擊「{}」", v["text"].as_str().unwrap_or(""))}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：action_input 分組 2/3（arm 逐字搬移，順序不變）
    fn action_input_b(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "type" => browser_result({
                let selector = params["selector"].as_str().unwrap_or("").to_string();
                let value = params["value"].as_str().unwrap_or("").to_string();
                if selector.is_empty() {
                    return Err(BrowserError::bad_request("type 需要 selector（先 meowse_browser_extract 看元素清單）".into()));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.guard_checkout(&mut cdp, "type")?;
                let clear = params["clear"].as_bool().unwrap_or(true);
                let js = format!(
                    r#"(function(){{ {checkout}
                      var el=document.querySelector({sel});
                      if(!el) return JSON.stringify({{ok:false,error:'找不到元素：'+{sel}}});
                      if(__meowseSensitive(el)) return JSON.stringify({{ok:false,needsTakeover:true,
                        error:'目標是密碼/信用卡/驗證碼欄位（type='+(el.getAttribute('type')||'')+'），agent 絕不輸入'}});
                      el.scrollIntoView({{block:'center'}});el.focus();
                      var val={val};
                      if(el.isContentEditable){{ el.textContent=val; }}
                      else {{
                        var proto=el.tagName==='TEXTAREA'?HTMLTextAreaElement.prototype:HTMLInputElement.prototype;
                        var setter=Object.getOwnPropertyDescriptor(proto,'value');
                        var next={clear}?val:(el.value+val);
                        if(setter&&setter.set) setter.set.call(el,next); else el.value=next;
                      }}
                      el.dispatchEvent(new Event('input',{{bubbles:true}}));
                      el.dispatchEvent(new Event('change',{{bubbles:true}}));
                      return JSON.stringify({{ok:true,tag:el.tagName.toLowerCase(),
                        type:(el.getAttribute('type')||''),length:val.length,url:location.href}});
                    }})()"#,
                    checkout = CHECKOUT_JS,
                    sel = serde_json::to_string(&selector).unwrap(),
                    val = serde_json::to_string(&value).unwrap(),
                    clear = clear,
                );
                let v = cdp.eval_json(&js, Duration::from_secs(10))?;
                self.check_takeover(&v)?;
                if v["ok"].as_bool() != Some(true) {
                    return Err(BrowserError::bad_request(
                        v["error"].as_str().unwrap_or("type 失敗").to_string(),
                    ));
                }
                self.save_console(&cdp);
                // activity 不記輸入內容，只記長度
                Ok(json!({"ok": true, "typed": v["length"], "selector": selector,
                          "activityDetail": format!("輸入 {} 字到 {}", value.chars().count(), selector)}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：action_input 分組 3/3（arm 逐字搬移，順序不變）
    fn action_input_c(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "select" => browser_result({
                let selector = params["selector"].as_str().unwrap_or("").to_string();
                let value = params["value"].as_str().unwrap_or("").to_string();
                if selector.is_empty() || value.is_empty() {
                    return Err(BrowserError::bad_request("select 需要 selector 與 value（選項 value 或文字）".into()));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.guard_checkout(&mut cdp, "select")?;
                let js = format!(
                    r#"(function(){{
                      var el=document.querySelector({sel});
                      if(!el||el.tagName!=='SELECT') return JSON.stringify({{ok:false,error:'找不到 select 元素'}});
                      var want={val};var hit=null;
                      [].slice.call(el.options).forEach(function(o){{
                        if(o.value===want||o.text.trim()===want) hit=o;
                      }});
                      if(!hit) return JSON.stringify({{ok:false,error:'沒有這個選項：'+want,
                        options:[].slice.call(el.options).map(function(o){{return o.text.trim()}}).slice(0,30)}});
                      el.value=hit.value;
                      el.dispatchEvent(new Event('input',{{bubbles:true}}));
                      el.dispatchEvent(new Event('change',{{bubbles:true}}));
                      return JSON.stringify({{ok:true,value:hit.value,text:hit.text.trim()}});
                    }})()"#,
                    sel = serde_json::to_string(&selector).unwrap(),
                    val = serde_json::to_string(&value).unwrap(),
                );
                let v = cdp.eval_json(&js, Duration::from_secs(10))?;
                if v["ok"].as_bool() != Some(true) {
                    return Err(BrowserError::bad_request(format!(
                        "{}（可用選項：{}）",
                        v["error"].as_str().unwrap_or("select 失敗"),
                        v["options"].to_string()
                    )));
                }
                Ok(json!({"ok": true, "selected": v["text"], "value": v["value"],
                          "activityDetail": format!("選擇「{}」", v["text"].as_str().unwrap_or(""))}))
            }),
            _ => Ok(None),
        }
    }


    /// 瀏覽器 scroll/key/evaluate/upload 動作（Phase2 自 action_inner 抽出，arm 本體逐字搬移）
    pub(super) fn action_keys(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        if let Some(v) = self.action_keys_a(action, params, source)? { return Ok(Some(v)); }
        if let Some(v) = self.action_keys_b(action, params, source)? { return Ok(Some(v)); }
        if let Some(v) = self.action_keys_c(action, params, source)? { return Ok(Some(v)); }
        Ok(None)
    }

    /// Phase5：action_keys 分組 1/3（arm 逐字搬移，順序不變）
    fn action_keys_a(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "scroll" => browser_result({
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                let selector = params["selector"].as_str().unwrap_or("");
                let dy = params["dy"].as_i64().unwrap_or(600);
                let js = if !selector.is_empty() {
                    format!(
                        "(function(){{var el=document.querySelector({});if(!el)return JSON.stringify({{ok:false,error:'找不到元素'}});el.scrollIntoView({{block:'center'}});return JSON.stringify({{ok:true,scrollY:window.scrollY}});}})()",
                        serde_json::to_string(selector).unwrap()
                    )
                } else {
                    format!(
                        "(function(){{window.scrollBy(0,{});return JSON.stringify({{ok:true,scrollY:window.scrollY}});}})()",
                        dy
                    )
                };
                let v = cdp.eval_json(&js, Duration::from_secs(10))?;
                if v["ok"].as_bool() != Some(true) {
                    return Err(BrowserError::bad_request(v["error"].as_str().unwrap_or("scroll 失敗").into()));
                }
                Ok(json!({"ok": true, "scrollY": v["scrollY"], "activityDetail": "捲動頁面"}))
            }),
            "key" => browser_result({
                let key = params["key"].as_str().unwrap_or("").to_string();
                if key.is_empty() {
                    return Err(BrowserError::bad_request("key 需要 key（如 Enter/Tab/Escape/ArrowDown）".into()));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.guard_checkout(&mut cdp, "key")?;
                let code = key_code(&key);
                let mut down = json!({"type": "keyDown", "key": key, "code": code});
                if key == "Enter" {
                    down["text"] = json!("\r");
                }
                cdp.call("Input.dispatchKeyEvent", down, Duration::from_secs(5))?;
                cdp.call(
                    "Input.dispatchKeyEvent",
                    json!({"type": "keyUp", "key": key, "code": code}),
                    Duration::from_secs(5),
                )?;
                effects::pause(Duration::from_millis(400));
                let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
                Ok(json!({"ok": true, "key": key, "url": info["url"], "title": info["title"],
                          "activityDetail": format!("按鍵 {}", key)}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：action_keys 分組 2/3（arm 逐字搬移，順序不變）
    fn action_keys_b(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "evaluate" => browser_result({
                let expression = params["expression"].as_str().unwrap_or("").to_string();
                if expression.trim().is_empty() {
                    return Err(BrowserError::bad_request("evaluate 需要 expression".into()));
                }
                evaluate_guard(&expression)?;
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                let v = cdp.eval(&expression, Duration::from_secs(15))?;
                self.save_console(&cdp);
                let text = match &v {
                    Value::String(s) => s.clone(),
                    Value::Null => "null".into(),
                    other => other.to_string(),
                };
                let truncated = text.chars().count() > 8000;
                Ok(json!({"ok": true,
                          "result": text.chars().take(8000).collect::<String>(),
                          "truncated": truncated,
                          "activityDetail": format!("evaluate（{} 字 expression）", expression.chars().count())}))
            }),
            _ => Ok(None),
        }
    }

    /// Phase5：action_keys 分組 3/3（arm 逐字搬移，順序不變）
    fn action_keys_c(&self, action: &str, params: &Value, source: &str) -> BResult<Option<Value>> {
        match action {
            "upload" => browser_result({
                // 上傳需核准（app 層 ask 卡）；這裡只做執行
                let selector = params["selector"].as_str().unwrap_or("").to_string();
                let path = params["path"].as_str().unwrap_or("").to_string();
                if selector.is_empty() || path.is_empty() {
                    return Err(BrowserError::bad_request("upload 需要 selector 與本機檔案 path".into()));
                }
                if !Path::new(&path).is_file() {
                    return Err(BrowserError::bad_request(format!("上傳檔案不存在：{}", path)));
                }
                let port = self.ensure_running(source)?;
                let target = self.target(port, params["tabId"].as_str())?;
                let mut cdp = self.connect_target(&target)?;
                self.guard_checkout(&mut cdp, "upload")?;
                cdp.call("DOM.enable", json!({}), Duration::from_secs(5))?;
                let doc = cdp.call("DOM.getDocument", json!({"depth": 0}), Duration::from_secs(5))?;
                let root_id = doc["root"]["nodeId"].as_i64().unwrap_or(0);
                let found = cdp.call(
                    "DOM.querySelector",
                    json!({"nodeId": root_id, "selector": selector}),
                    Duration::from_secs(5),
                )?;
                let node_id = found["nodeId"].as_i64().unwrap_or(0);
                if node_id == 0 {
                    return Err(BrowserError::bad_request(format!("找不到上傳欄位：{}", selector)));
                }
                cdp.call(
                    "DOM.setFileInputFiles",
                    json!({"nodeId": node_id, "files": [path]}),
                    Duration::from_secs(10),
                )?;
                let file_name = Path::new(&path)
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default();
                Ok(json!({"ok": true, "uploaded": file_name,
                          "activityDetail": format!("上傳檔案 {}", file_name)}))
            }),
            _ => Ok(None),
        }
    }



    fn connect_target(&self, target: &Value) -> BResult<Cdp> {
        let ws_url = target["webSocketDebuggerUrl"].as_str().ok_or_else(|| {
            BrowserError::crashed("分頁沒有 webSocketDebuggerUrl（可能已關閉）".into())
        })?;
        let mut cdp = Cdp::connect_ws_url(ws_url)?;
        cdp.enable();
        if let Some(id) = target["id"].as_str() {
            self.inner.lock_recover().active_tab = id.to_string();
        }
        Ok(cdp)
    }


    /// page-level 下載行為（Browser-level 在某些 Chrome 版本不生效，雙保險）
    fn page_download_behavior(&self, cdp: &mut Cdp) {
        let _ = effects::ensure_dir_all(self.downloads_dir());
        let _ = cdp.call(
            "Page.setDownloadBehavior",
            json!({"behavior": "allow",
                   "downloadPath": self.downloads_dir().display().to_string()}),
            Duration::from_secs(5),
        );
    }


    fn save_console(&self, cdp: &Cdp) {
        if !cdp.console.is_empty() {
            self.inner.lock_recover().console = cdp.console.clone();
        }
    }


    /// 結帳頁守門：click/type/select/key/upload 前檢查
    fn guard_checkout(&self, cdp: &mut Cdp, action: &str) -> BResult<()> {
        let info = cdp.eval_json(&page_info_js(), Duration::from_secs(5)).unwrap_or(json!({}));
        if info["isCheckout"].as_bool().unwrap_or(false) {
            return Err(BrowserError::takeover(format!(
                "目前是結帳/付款頁（{}），agent 停下不執行 {}，請使用者接管完成付款",
                url_for_log(info["url"].as_str().unwrap_or("")),
                action
            )));
        }
        Ok(())
    }


    fn check_takeover(&self, v: &Value) -> BResult<()> {
        if v["needsTakeover"].as_bool().unwrap_or(false) {
            return Err(BrowserError::takeover(
                v["error"].as_str().unwrap_or("需要使用者接管").to_string(),
            ));
        }
        Ok(())
    }

}


pub fn normalize_url(url: &str) -> String {
    let u = url.trim();
    if u.contains("://") || u.starts_with("data:") || u.starts_with("about:") || u.starts_with("file:") {
        u.to_string()
    } else {
        // 沒寫 scheme：localhost/內網 IP 用 http，其餘 https
        let host = url_host(&format!("http://{}", u));
        if is_local_host(&host) || host.chars().all(|c| c.is_ascii_digit() || c == '.') {
            format!("http://{}", u)
        } else {
            format!("https://{}", u)
        }
    }
}


fn key_code(key: &str) -> String {
    match key {
        "Enter" => "Enter".into(),
        "Tab" => "Tab".into(),
        "Escape" => "Escape".into(),
        "Backspace" => "Backspace".into(),
        "Delete" => "Delete".into(),
        "ArrowUp" | "ArrowDown" | "ArrowLeft" | "ArrowRight" => key.into(),
        "PageUp" | "PageDown" | "Home" | "End" => key.into(),
        " " => "Space".into(),
        other if other.chars().count() == 1 => {
            let c = other.chars().next().unwrap();
            if c.is_ascii_alphabetic() {
                format!("Key{}", c.to_ascii_uppercase())
            } else if c.is_ascii_digit() {
                format!("Digit{}", c)
            } else {
                other.into()
            }
        }
        other => other.into(),
    }
}
