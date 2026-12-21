// Runs only in an isolated WebKit content world. No page or model supplied JavaScript.
// Capture and dispatch share the same hit test, in a single renderer task.
async function control(request) {
  const {origin, action, expected, text, direction, key, timeout} = request;
  if (location.origin !== origin || window.top !== window) return {error: "Browser origin changed"};
  if (action === "wait") {
    return await new Promise(resolve => {
      const done = () => {
        observer.disconnect();
        clearTimeout(timer);
        removeEventListener("scroll", done, true);
        resolve(true);
      };
      const observer = new MutationObserver(done);
      const timer = setTimeout(done, timeout);
      observer.observe(document, {childList:true, attributes:true, characterData:true, subtree:true});
      addEventListener("scroll", done, {once:true, capture:true});
    });
  }
  const state = globalThis.__soteria ||= {ids: new WeakMap(), next:0, epoch:Array.from(crypto.getRandomValues(new Uint32Array(3))).join("-")};
  const trim = s => (s || "").replace(/\s+/g, " ").trim().slice(0, 160);
  const elements = [];
  const visible = el => {
    const r = el.getBoundingClientRect(), css = getComputedStyle(el);
    if (css.visibility !== "visible" || css.display === "none" || Number(css.opacity) === 0 ||
        el.closest("[inert],[aria-hidden=true],dialog:not([open])")) return null;
    const x = Math.max(0, r.left), y = Math.max(0, r.top);
    const w = Math.min(innerWidth,r.right)-x, h = Math.min(innerHeight,r.bottom)-y;
    if (w < 2 || h < 2) return null;
    const hit = document.elementFromPoint(x+w/2,y+h/2);
    return hit && (hit === el || el.contains(hit)) ? [x,y,w,h].map(Math.round) : null;
  };
  const selector = "button,a[href],input,textarea,select,[role],[contenteditable=true],h1,h2,h3,h4,h5,h6,p,li,label,summary,output,[tabindex]";
  const nodes = document.querySelectorAll(selector);
  const add = (el, scrollRoot) => {
    const rect = scrollRoot ? [0,0,innerWidth,innerHeight] : visible(el);
    if (!rect || el.matches("input[type=hidden],input[type=password],input[type=file]") ||
        /password|one-time-code|cc-|webauthn/i.test(el.autocomplete || "")) return;
    const tag = el.localName, role = scrollRoot ? "document" : (el.getAttribute("role") || el.type || tag);
    const editable = el.matches("textarea") || (tag==="input" && ["text","email","search","tel","url"].includes(el.type));
    if (editable && (el.value.length > 512 || /password|passcode|token|secret|credit.?card|otp/i.test([el.name,el.id,el.placeholder,el.getAttribute("aria-label")].join(" ")))) return;
    const label = scrollRoot ? "Page" : trim(el.getAttribute("aria-label") ||
        (el.labels && el.labels[0]?.innerText) || el.placeholder || el.title ||
        (editable ? el.name : el.innerText) || (el.type==="submit" && el.value) || el.alt || "");
    const enabled = !el.matches(":disabled,[aria-disabled=true]") && !el.closest("[aria-disabled=true]");
    const actions = [];
    if (enabled && !scrollRoot && el.matches("button,a[href],summary,input,[role=button],[role=checkbox],[role=tab],[role=link]")) {
      if (!el.matches("[download],a[target=_blank]") && (tag !== "a" || new URL(el.href,location.href).origin === origin))
        actions.push("click");
    }
    if (enabled && editable && !el.readOnly) actions.push("type","press");
    if (el.scrollHeight > el.clientHeight+1 && (scrollRoot || /auto|scroll/.test(getComputedStyle(el).overflowY)))
      actions.push("scroll");
    if (!label && !actions.length) return;
    // A reused link or form node is a new target when its destination changes.
    const signature = JSON.stringify([location.href, el.href, el.formAction, el.form?.action, el.form?.method]);
    if (state.ids.get(el)?.signature !== signature) state.ids.set(el, {signature, id:++state.next});
    const item = {
      uid: state.epoch + "-" + state.ids.get(el).id, role: trim(role), label, rect, enabled, actions,
      checked: el.matches("input[type=checkbox],input[type=radio]") ? !!el.checked : null,
      scroll: actions.includes("scroll") ? Math.round(el.scrollTop) : null,
      value: editable ? el.value : null
    };
    if (!action) { elements.push(item); return; }
    if (expected.uid !== item.uid) return;
    if (!enabled || !actions.includes(action) || Object.keys(item).some(k => JSON.stringify(item[k]) !== JSON.stringify(expected[k])))
      return {error:"Element changed or is disabled"};
    if (action === "click") el.click();
    else if (action === "type") {
      const proto = tag === "input" ? HTMLInputElement.prototype : HTMLTextAreaElement.prototype;
      Object.getOwnPropertyDescriptor(proto,"value").set.call(el,text);
      el.dispatchEvent(new Event("input",{bubbles:true}));
      el.dispatchEvent(new Event("change",{bubbles:true}));
    } else if (action === "scroll") {
      el.scrollBy({top:(direction==="up"?-1:1)*Math.max(40,el.clientHeight*0.75),behavior:"instant"});
    } else if (action === "press") {
      if (key === "Enter" && el.form) el.form.requestSubmit();
      else {
        el.focus({preventScroll:true});
        if (document.activeElement!==el) return {error:"Field could not be focused"};
        for (const type of ["keydown","keyup"]) el.dispatchEvent(new KeyboardEvent(type,{key,code:key,bubbles:true,cancelable:true}));
      }
    }
    return {dispatched:true};
  };
  if (document.scrollingElement) {
    const result = add(document.scrollingElement,true);
    if (result) return result;
  }
  for (const el of nodes) {
    if (elements.length >= 120) break;
    const result = add(el,false);
    if (result) return result;
  }
  return action ? {error:"Target no longer exists"} :
    {title:trim(document.title), width:innerWidth, height:innerHeight, elements};
}
