export {};

for (const table of document.querySelectorAll<HTMLTableElement>(
  "table[data-sortable]",
)) {
  const body = table.tBodies[0];
  const headers = [...table.querySelectorAll<HTMLTableCellElement>("thead th")];
  for (const button of table.querySelectorAll<HTMLButtonElement>(
    "thead button",
  )) {
    button.addEventListener("click", () => {
      const column = Number(button.dataset.column);
      const header = headers[column];
      const ascending = header.getAttribute("aria-sort") !== "ascending";
      const numeric = button.dataset.kind === "number";
      const value = (row: HTMLTableRowElement) =>
        row.cells[column].dataset.value ?? "";
      const rows = [...body.rows].sort((a, b) => {
        const [left, right] = [value(a), value(b)];
        if (numeric) {
          if (left === "" || right === "") return left === "" ? 1 : -1;
          return (Number(left) - Number(right)) * (ascending ? 1 : -1);
        }
        return left.localeCompare(right) * (ascending ? 1 : -1);
      });
      body.append(...rows);
      for (const other of headers) other.removeAttribute("aria-sort");
      header.setAttribute("aria-sort", ascending ? "ascending" : "descending");
    });
  }
}
for (const select of document.querySelectorAll<HTMLSelectElement>(
  "select[data-filter]",
)) {
  select.addEventListener("change", () => {
    const table = select.closest("details")?.querySelector("tbody");
    for (const row of table?.rows ?? [])
      row.hidden = select.value !== "" && row.dataset.category !== select.value;
  });
}
