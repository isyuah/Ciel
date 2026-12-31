(x, y) => {
    const element = document.elementFromPoint(x, y);
    if (!element) return null;
    const path = [];
    for (let node = element; node && path.length < 10; node = node.parentElement) {
        if (node.id) {
            path.unshift("#" + CSS.escape(node.id));
            break;
        }
        let segment = node.localName;
        const classes = Array.from(node.classList).slice(0, 3);
        for (const name of classes) segment += "." + CSS.escape(name);
        if (node.parentElement && node.parentElement.querySelectorAll(":scope > " + segment).length > 1) {
            const siblings = Array.from(node.parentElement.children);
            segment += ":nth-child(" + (siblings.indexOf(node) + 1) + ")";
        }
        path.unshift(segment);
    }
    const rect = element.getBoundingClientRect();
    const style = getComputedStyle(element);
    const properties = ["display", "position", "color", "background-color", "font-size", "font-weight",
        "line-height", "padding", "margin", "gap", "border", "border-radius", "align-items", "justify-content"];
    const left = Math.max(0, Math.floor(rect.left));
    const top = Math.max(0, Math.floor(rect.top));
    const width = Math.min(innerWidth, Math.ceil(rect.right)) - left;
    const height = Math.min(innerHeight, Math.ceil(rect.bottom)) - top;
    return {
        selector: path.join(" > ").slice(0, 1024),
        tag: element.localName,
        text: (element.innerText || element.getAttribute("aria-label") || "").trim().slice(0, 400),
        size: [Math.round(rect.width), Math.round(rect.height)],
        styles: properties.map(name => name + ": " + style.getPropertyValue(name).slice(0, 120)).join("; "),
        scroll: [scrollX, scrollY],
        box: [left, top, width, height]
    };
}
