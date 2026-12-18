<script>
  export let userId
  async function load(id){ const res = await fetch(`/api/users/${id}`); if(!res.ok) throw new Error('failed'); return res.json() }
  $: promise = load(userId)
</script>

{#await promise}
  <p>Loading…</p>
{:then user}
  <h1 title="{user.name}">Hello {user.name}!</h1>
  {#if user.admin}<span class="badge">admin</span>{:else if user.staff}<span class="badge">staff</span>{:else}<span>member</span>{/if}
{:catch error}
  <p style="color: red">{error.message}</p>
{/await}

<style lang="scss">
  h1 { font-size: 2rem; .badge { margin-left: 4px } }
</style>
