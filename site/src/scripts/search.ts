type Hit = { url: string; title: string; excerpt: string };
type Page = {
  url: string;
  meta: { title?: string };
  excerpt: string;
  sub_results: Hit[];
};
type Pagefind = {
  debouncedSearch(
    query: string,
  ): Promise<{ results: { data(): Promise<Page> }[] } | null>;
};

const pagesShown = 8;
const sectionsShown = 3;

export async function startSearch(dialog: HTMLDialogElement) {
  const input = dialog.querySelector("input")!;
  const list = dialog.querySelector<HTMLElement>("[data-search-list]")!;
  const status = dialog.querySelector<HTMLElement>("[data-search-status]")!;
  const index = "/pagefind/pagefind.js";

  const row = (url: string, title: string, excerpt: string, sub: boolean) => {
    const link = document.createElement("a");
    link.href = url;
    if (sub) link.className = "sub";
    const name = document.createElement("strong");
    name.textContent = title;
    const text = document.createElement("span");
    text.innerHTML = excerpt;
    link.append(name, text);
    return link;
  };

  const show = (pages: Page[], total: number) => {
    const rows = pages.flatMap((page) => {
      const title = page.meta.title ?? page.url;
      const sections = page.sub_results
        .filter((hit) => hit.url !== page.url)
        .slice(0, sectionsShown);
      return [
        row(page.url, title, page.excerpt, false),
        ...sections.map((hit) => row(hit.url, hit.title, hit.excerpt, true)),
      ];
    });
    rows[0]?.toggleAttribute("data-first", true);
    list.replaceChildren(...rows);
    list.scrollTop = 0;
    status.textContent = `${total} ${total === 1 ? "page" : "pages"}`;
  };

  dialog.addEventListener("keydown", (event) => {
    if (event.key !== "ArrowDown" && event.key !== "ArrowUp") {
      if (event.key === "Enter" && event.target === input)
        list.querySelector("a")?.click();
      return;
    }
    const links = [...list.querySelectorAll("a")];
    const at = links.indexOf(document.activeElement as HTMLAnchorElement);
    const next = event.key === "ArrowDown" ? at + 1 : at - 1;
    event.preventDefault();
    (next < 0 ? input : links[Math.min(next, links.length - 1)])?.focus();
  });
  list.addEventListener("click", (event) => {
    if ((event.target as Element).closest("a")) dialog.close();
  });

  let pagefind: Pagefind;
  try {
    pagefind = await import(/* @vite-ignore */ index);
  } catch {
    status.textContent = "Search is available on the built site.";
    return;
  }
  const search = async () => {
    const query = input.value.trim();
    if (!query) {
      list.replaceChildren();
      status.textContent = "";
      return;
    }
    const found = await pagefind.debouncedSearch(query);
    if (!found) return;
    const pages = await Promise.all(
      found.results.slice(0, pagesShown).map((result) => result.data()),
    );
    if (input.value.trim() === query) show(pages, found.results.length);
  };
  input.addEventListener("input", search);
  await search();
}
