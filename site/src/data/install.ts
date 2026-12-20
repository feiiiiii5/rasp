export type InstallOption = {
  id: string;
  label: string;
  command: string;
  coming?: boolean;
};

export type InstallGroup = {
  id: string;
  label: string;
  options: InstallOption[];
};

const site = "https://rasp.pulkit.page";

export const installGroups: InstallGroup[] = [
  {
    id: "js",
    label: "JavaScript",
    options: [
      { id: "npm", label: "npm", command: "npm i -g @pulkitxm/rasp" },
      {
        id: "npm-prefix",
        label: "npm --prefix",
        command: "npm i -g --prefix ~/.local @pulkitxm/rasp",
      },
      { id: "bun", label: "bun", command: "bun add -g @pulkitxm/rasp" },
      { id: "pnpm", label: "pnpm", command: "pnpm add -g @pulkitxm/rasp" },
      { id: "yarn", label: "yarn", command: "yarn global add @pulkitxm/rasp" },
      {
        id: "deno",
        label: "deno",
        command: "deno install -g -A -n rasp npm:@pulkitxm/rasp",
      },
      { id: "npx", label: "npx", command: "npx @pulkitxm/rasp" },
      { id: "bunx", label: "bunx", command: "bunx @pulkitxm/rasp" },
      { id: "pnpm-dlx", label: "pnpm dlx", command: "pnpm dlx @pulkitxm/rasp" },
      { id: "yarn-dlx", label: "yarn dlx", command: "yarn dlx @pulkitxm/rasp" },
      {
        id: "deno-run",
        label: "deno run",
        command: "deno run -A npm:@pulkitxm/rasp",
      },
    ],
  },
  {
    id: "brew",
    label: "Homebrew",
    options: [
      { id: "brew", label: "brew", command: "brew install pulkitxm/tap/rasp" },
    ],
  },
  {
    id: "curl",
    label: "Install script",
    options: [
      {
        id: "curl",
        label: "curl",
        command: `curl -fsSL ${site}/install.sh | sh`,
      },
    ],
  },
  {
    id: "windows",
    label: "Windows",
    options: [
      {
        id: "powershell",
        label: "powershell",
        command: `powershell -c "irm ${site}/install.ps1 | iex"`,
      },
      {
        id: "scoop",
        label: "scoop",
        command:
          "scoop bucket add pulkitxm https://github.com/pulkitxm/scoop-bucket; scoop install rasp",
      },
      {
        id: "winget",
        label: "winget",
        command: "winget install Pulkitxm.Rasp",
        coming: true,
      },
      {
        id: "choco",
        label: "choco",
        command: "choco install rasp",
        coming: true,
      },
    ],
  },
  {
    id: "linux",
    label: "Linux",
    options: [
      {
        id: "apt",
        label: "apt",
        command: [
          "sudo install -d -m 0755 /etc/apt/keyrings",
          `curl -fsSL ${site}/apt/rasp.asc | sudo tee /etc/apt/keyrings/rasp.asc >/dev/null`,
          `echo "deb [arch=$(dpkg --print-architecture) signed-by=/etc/apt/keyrings/rasp.asc] ${site}/apt stable main" | sudo tee /etc/apt/sources.list.d/rasp.list >/dev/null`,
          "sudo apt update && sudo apt install rasp",
        ].join("\n"),
      },
      {
        id: "dnf",
        label: "dnf",
        command: `sudo curl -fsSLo /etc/yum.repos.d/rasp.repo ${site}/rpm/rasp.repo\nsudo dnf install rasp`,
      },
      {
        id: "zypper",
        label: "zypper",
        command: `sudo zypper addrepo ${site}/rpm/rasp.repo\nsudo zypper install rasp`,
      },
      {
        id: "apk",
        label: "apk",
        command: `wget -qO /etc/apk/keys/rasp.rsa.pub ${site}/apk/rasp.rsa.pub\necho ${site}/apk >> /etc/apk/repositories\napk add rasp`,
      },
      {
        id: "pacman",
        label: "pacman",
        command:
          "curl -fsSLO https://github.com/pulkitxm/rasp/releases/latest/download/rasp-x86_64.pkg.tar.zst\nsudo pacman -U rasp-x86_64.pkg.tar.zst",
      },
      {
        id: "snap",
        label: "snap",
        command: "sudo snap install rasp",
        coming: true,
      },
      { id: "aur", label: "aur", command: "yay -S rasp-bin", coming: true },
    ],
  },
  {
    id: "python",
    label: "Python",
    options: [
      { id: "uvx", label: "uvx", command: "uvx --from rasp-cli rasp" },
      { id: "uv", label: "uv tool", command: "uv tool install rasp-cli" },
      { id: "pipx", label: "pipx", command: "pipx install rasp-cli" },
      {
        id: "uv-run",
        label: "uv tool run",
        command: "uv tool run --from rasp-cli rasp",
      },
      {
        id: "pipx-run",
        label: "pipx run",
        command: "pipx run --spec rasp-cli rasp",
      },
      {
        id: "conda",
        label: "conda",
        command: "conda install -c conda-forge rasp",
        coming: true,
      },
      {
        id: "pixi",
        label: "pixi",
        command: "pixi global install rasp",
        coming: true,
      },
    ],
  },
  {
    id: "cargo",
    label: "Cargo",
    options: [
      {
        id: "binstall",
        label: "binstall",
        command: "cargo binstall rasp-cli",
      },
      {
        id: "cargo",
        label: "cargo",
        command: "cargo install rasp-cli --locked",
      },
    ],
  },
  {
    id: "docker",
    label: "Docker",
    options: [
      {
        id: "dockerhub",
        label: "docker",
        command: 'docker run --rm -v "$PWD:/work" pulkitxm/rasp',
      },
      {
        id: "ghcr",
        label: "ghcr",
        command: 'docker run --rm -v "$PWD:/work" ghcr.io/pulkitxm/rasp',
      },
    ],
  },
  {
    id: "more",
    label: "More",
    options: [
      {
        id: "nix",
        label: "nix",
        command: "nix profile install github:pulkitxm/rasp",
      },
      {
        id: "nix-run",
        label: "nix run",
        command: "nix run github:pulkitxm/rasp",
      },
      {
        id: "nix-shell",
        label: "nix shell",
        command: "nix shell github:pulkitxm/rasp",
      },
      {
        id: "mise",
        label: "mise",
        command: "mise use -g github:pulkitxm/rasp",
      },
      {
        id: "proto",
        label: "proto",
        command:
          "proto plugin add rasp https://raw.githubusercontent.com/pulkitxm/rasp/main/packaging/proto.toml --to user\nproto install rasp --pin global",
      },
      { id: "eget", label: "eget", command: "eget pulkitxm/rasp" },
      {
        id: "ubi",
        label: "ubi",
        command: "ubi --project pulkitxm/rasp --in ~/.local/bin",
      },
    ],
  },
];

export function optionText(option: InstallOption): string {
  return option.coming ? `${option.label} (soon)` : option.label;
}
