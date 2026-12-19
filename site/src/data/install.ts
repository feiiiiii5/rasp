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
    command: 'powershell -c "irm https://rasp.pulkit.page/install.ps1 | iex"',
  },
  { id: "brew", label: "brew", command: "brew install pulkitxm/tap/rasp" },
  { id: "npm", label: "npm", command: "npm i -g @pulkitxm/rasp" },
  { id: "bun", label: "bun", command: "bun add -g @pulkitxm/rasp" },
  { id: "pnpm", label: "pnpm", command: "pnpm add -g @pulkitxm/rasp" },
  { id: "yarn", label: "yarn", command: "yarn global add @pulkitxm/rasp" },
  {
    id: "deno",
    label: "deno",
    command: "deno install -g -A -n rasp npm:@pulkitxm/rasp",
  },
  { id: "uvx", label: "uvx", command: "uvx --from rasp-cli rasp" },
  { id: "uv", label: "uv", command: "uv tool install rasp-cli" },
  { id: "pipx", label: "pipx", command: "pipx install rasp-cli" },
  {
    id: "scoop",
    label: "Scoop",
    command:
      "scoop bucket add pulkitxm https://github.com/pulkitxm/scoop-bucket; scoop install rasp",
  },
  {
    id: "nix",
    label: "Nix",
    command: "nix profile install github:pulkitxm/rasp",
  },
  { id: "mise", label: "mise", command: "mise use -g github:pulkitxm/rasp" },
  {
    id: "docker",
    label: "Docker",
    command: 'docker run --rm -v "$PWD:/work" pulkitxm/rasp',
  },
  {
    id: "pacman",
    label: "pacman",
    command:
      "curl -fsSLO https://github.com/pulkitxm/rasp/releases/latest/download/rasp-x86_64.pkg.tar.zst && sudo pacman -U rasp-x86_64.pkg.tar.zst",
  },
  {
    id: "winget",
    label: "WinGet",
    command: "winget install Pulkitxm.Rasp",
    coming: true,
  },
  {
    id: "choco",
    label: "Chocolatey",
    command: "choco install rasp",
    coming: true,
  },
  {
    id: "cargo",
    label: "cargo",
    command: "cargo binstall rasp-cli",
    coming: true,
  },
  {
    id: "snap",
    label: "Snap",
    command: "sudo snap install rasp",
    coming: true,
  },
  { id: "aur", label: "AUR", command: "yay -S rasp-bin", coming: true },
];
