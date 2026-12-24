document.querySelector("[data-theme-toggle]")?.addEventListener("click", () => {
  const root = document.documentElement;
  const current =
    root.dataset.theme ??
    (matchMedia("(prefers-color-scheme: light)").matches ? "light" : "dark");
  const next = current === "light" ? "dark" : "light";
  root.dataset.theme = next;
  try {
    localStorage.setItem("rasp-theme", next);
  } catch {}
});

const menu = document.querySelector<HTMLElement>("#menu");
menu?.addEventListener("focusout", (event) => {
  const to = event.relatedTarget as Node | null;
  if (to && !menu.contains(to) && menu.matches(":popover-open"))
    menu.hidePopover();
});
menu?.addEventListener("click", (event) => {
  if ((event.target as Element).closest("a") && menu.matches(":popover-open"))
    menu.hidePopover();
});

const dialog = document.querySelector<HTMLDialogElement>("[data-search]");
let started = false;
const openSearch = async () => {
  if (!dialog || dialog.open) return;
  dialog.showModal();
  dialog.querySelector("input")?.select();
  if (started) return;
  started = true;
  const { startSearch } = await import("./search");
  await startSearch(dialog);
};
document
  .querySelector("[data-search-open]")
  ?.addEventListener("click", openSearch);
dialog?.addEventListener("click", (event) => {
  if (event.target === dialog) dialog.close();
});
document.addEventListener("keydown", (event) => {
  const typing =
    event.target instanceof HTMLElement &&
    (event.target.isContentEditable ||
      /^(INPUT|TEXTAREA|SELECT)$/.test(event.target.tagName));
  if (
    (event.key === "k" && (event.metaKey || event.ctrlKey)) ||
    (event.key === "/" && !typing)
  ) {
    event.preventDefault();
    openSearch();
  }
});

const copyStatus = document.querySelector("[data-copy-status]");
document.addEventListener("click", async (event) => {
  const button = (event.target as Element | null)?.closest<HTMLButtonElement>(
    "[data-copy], [data-copy-pre]",
  );
  if (!button || !copyStatus) return;
  const pre = button.parentElement?.querySelector("pre");
  const text = button.dataset.copy ?? pre?.innerText.replace(/\n$/, "") ?? "";
  try {
    await navigator.clipboard.writeText(text);
    button.dataset.copied = "";
    copyStatus.textContent = "Copied";
  } catch {
    copyStatus.textContent = "Could not copy, select the text instead";
  }
  setTimeout(() => {
    delete button.dataset.copied;
    copyStatus.textContent = "";
  }, 1400);
});

const toc = document.querySelector("[data-toc]");
if (toc?.checkVisibility()) {
  const links = new Map(
    [...toc.querySelectorAll<HTMLAnchorElement>("a")].map((link) => [
      decodeURIComponent(link.hash.slice(1)),
      link,
    ]),
  );
  const passed = new Set<string>();
  const observer = new IntersectionObserver(
    (entries) => {
      for (const { isIntersecting, target } of entries)
        if (isIntersecting) passed.add(target.id);
        else passed.delete(target.id);
      const id = [...links.keys()].findLast((key) => passed.has(key));
      toc.querySelector("[aria-current]")?.removeAttribute("aria-current");
      if (id) links.get(id)?.setAttribute("aria-current", "true");
    },
    { rootMargin: "1000000px 0px -70% 0px" },
  );
  for (const id of links.keys()) {
    const heading = document.getElementById(id);
    if (heading) observer.observe(heading);
  }
  toc.addEventListener("focusin", () => {
    const pushedUp =
      Number.parseFloat(getComputedStyle(toc).top) -
      toc.getBoundingClientRect().top;
    if (pushedUp > 0) scrollBy({ top: -pushedUp, behavior: "instant" });
  });
}

document.documentElement.dataset.scripts = "ready";
