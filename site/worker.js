const scripts = {
  "/install.sh": "text/x-shellscript; charset=utf-8",
  "/install.ps1": "text/plain; charset=utf-8",
};

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const type = scripts[url.pathname];
    if (!type) {
      return env.ASSETS.fetch(request);
    }
    const asset = await env.ASSETS.fetch(request);
    const response = new Response(asset.body, asset);
    response.headers.set("content-type", type);
    response.headers.set("cache-control", "public, max-age=300");
    return response;
  },
};
