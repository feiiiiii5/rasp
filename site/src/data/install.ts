export type InstallOption = {
  id: string;
  label: string;
  command: string;
  coming?: boolean;
};

export const installOptions: InstallOption[] = [
  {
    id: "curl",
    label: "curl",
    command: "curl -fsSL https://rasp.pulkit.page/install.sh | sh",
  },
  {
    id: "powershell",
    label: "PowerShell",
    command: "irm https://rasp.pulkit.page/install.ps1 | iex",
  },
  { id: "brew", label: "brew", command: "brew install pulkitxm/tap/rasp" },
  { id: "npm", label: "npm", command: "npx @pulkitxm/rasp", coming: true },
  {
    id: "cargo",
    label: "cargo",
    command: "cargo install rasp-cli",
    coming: true,
  },
  {
    id: "pypi",
    label: "PyPI",
    command: "uvx --from rasp-cli rasp",
    coming: true,
  },
];
