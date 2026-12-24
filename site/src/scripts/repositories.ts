type Cell = string | number | null;
type Part = { columns: string[]; rows: Cell[][] };

const shown = 50;
const pause = 150;
const parts = new Map<string, Promise<Part>>();
const ready = new Set<string>();

function load(sweep: string) {
  const known = parts.get(sweep);
  if (known) return known;
  const part = fetch(`/research/${sweep}.json`).then((response) => {
    if (!response.ok) throw new Error(`the server answered ${response.status}`);
    return response.json() as Promise<Part>;
  });
  part.then(
    () => ready.add(sweep),
    () => parts.delete(sweep),
  );
  parts.set(sweep, part);
  return part;
}

const wanted = [
  "repo",
  "files",
  "fmt --check",
  "lint",
  "spell",
  "second",
  "refused",
  "differ",
  "stopped",
  "clean",
];

const afterFmt = ["second", "refused", "differ"];

function written(name: string, value: Cell, stopped: string[]) {
  if (name === "clean") return value ? "yes" : "no";
  if (value === "") return "none";
  if (value !== null)
    return value.toLocaleString("en-US", { maximumSignificantDigits: 7 });
  if (stopped.includes(name)) return "stopped";
  return afterFmt.includes(name) && stopped.includes("fmt")
    ? "fmt stopped"
    : "not recorded";
}

function compare(left: Cell, right: Cell, ascending: boolean) {
  const [a, b] = [left ?? "", right ?? ""];
  if (a === "" || b === "") return a === b ? 0 : a === "" ? 1 : -1;
  const order =
    typeof a === "number" && typeof b === "number"
      ? a - b
      : String(a).localeCompare(String(b));
  return ascending ? order : -order;
}

for (const root of document.querySelectorAll<HTMLElement>(
  "[data-repositories]",
)) {
  const form = root.querySelector("form")!;
  const sweep = form.querySelector("select")!;
  const query = form.querySelector("input")!;
  const status = root.querySelector<HTMLElement>("[role=status]")!;
  const found = root.querySelector<HTMLElement>(".found")!;
  const more = root.querySelector<HTMLButtonElement>(".more")!;
  const body = root.querySelector("tbody")!;
  const headers = [...root.querySelectorAll<HTMLElement>("thead th")];
  let limit = shown;
  let column = 0;
  let ascending = true;
  let latest = 0;

  function cell(index: number, value: Cell, commit: string, stopped: string[]) {
    const name = wanted[index];
    const element = document.createElement("td");
    if (headers[index].classList.contains("num")) element.className = "num";
    if (name !== "repo") {
      element.textContent = written(name, value, stopped);
      return element;
    }
    element.className = "row-head";
    const link = document.createElement("a");
    link.href = `https://github.com/${value}/tree/${commit}`;
    link.textContent = String(value);
    element.append(link);
    return element;
  }

  async function show(focus = -1) {
    const turn = ++latest;
    if (!ready.has(sweep.value)) status.textContent = "Loading";
    let part: Part;
    try {
      part = await load(sweep.value);
    } catch (error) {
      if (turn !== latest) return;
      found.hidden = true;
      more.hidden = true;
      status.textContent = `The rows could not be loaded: ${(error as Error).message}`;
      return;
    }
    if (turn !== latest) return;
    const places = wanted.map((name) => part.columns.indexOf(name));
    const [commit, stopped] = ["commit", "stopped"].map((name) =>
      part.columns.indexOf(name),
    );
    const text = query.value
      .trim()
      .toLowerCase()
      .replace(/^(?:https?:\/\/)?github\.com\//, "")
      .replace(/\/$/, "");
    const rows = part.rows
      .filter((row) => String(row[0]).toLowerCase().includes(text))
      .toSorted((a, b) =>
        compare(a[places[column]], b[places[column]], ascending),
      );
    const visible = rows.slice(0, limit);
    body.replaceChildren(
      ...visible.map((row) => {
        const line = document.createElement("tr");
        line.append(
          ...places.map((place, index) =>
            cell(
              index,
              row[place],
              String(row[commit]),
              String(row[stopped]).split(", "),
            ),
          ),
        );
        return line;
      }),
    );
    for (const [index, header] of headers.entries())
      if (index === column)
        header.setAttribute(
          "aria-sort",
          ascending ? "ascending" : "descending",
        );
      else header.removeAttribute("aria-sort");
    found.hidden = rows.length === 0;
    more.hidden = rows.length <= limit;
    status.textContent = rows.length
      ? `${visible.length} of ${rows.length.toLocaleString("en-US")} repositories`
      : "No repository of this sweep has that name";
    body.rows[focus]?.querySelector("a")?.focus();
  }

  let waiting = 0;
  function restart() {
    clearTimeout(waiting);
    limit = shown;
    void show();
  }

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    restart();
  });
  sweep.addEventListener("change", restart);
  query.addEventListener("input", () => {
    clearTimeout(waiting);
    waiting = window.setTimeout(restart, pause);
  });
  more.addEventListener("click", () => {
    const first = limit;
    limit += shown;
    void show(first);
  });
  for (const button of root.querySelectorAll<HTMLButtonElement>("thead button"))
    button.addEventListener("click", () => {
      const next = Number(button.dataset.column);
      ascending = next === column ? !ascending : button.dataset.kind === "text";
      column = next;
      restart();
    });
}
