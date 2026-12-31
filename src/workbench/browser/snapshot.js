(() => {
    const controls = [];
    for (const el of document.querySelectorAll("a,button,input,textarea,select,[role=button],[contenteditable=true]")) {
        const r = el.getBoundingClientRect();
        const x = Math.round(r.left + r.width / 2), y = Math.round(r.top + r.height / 2);
        if (!r.width || !r.height || !el.contains(document.elementFromPoint(x, y))) continue;
        const label = el.getAttribute("aria-label") || el.placeholder || el.innerText || el.title || "";
        controls.push({tag: el.localName, label: label.trim().slice(0, 100), x, y});
        if (controls.length === 80) break;
    }
    return {title:document.title.slice(0,256), url: location.origin + location.pathname,
        viewport:[innerWidth, innerHeight], text:(document.body?.innerText || "").slice(0,6000), controls};
})()
