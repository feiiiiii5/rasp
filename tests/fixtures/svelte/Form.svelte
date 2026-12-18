<script context="module">
  export const prerender = true
</script>
<script>
  import { createEventDispatcher } from "svelte";
  const dispatch = createEventDispatcher();
  let email = "", password = "", remember = false;
  function submit() { dispatch("submit", { email, password, remember }) }
</script>

<svelte:head><title>Sign in</title></svelte:head>
<svelte:window on:keydown={(e) => e.key === "Escape" && dispatch("close")} />

<form on:submit|preventDefault={submit} class="form {remember ? 'remember' : ''}" novalidate>
  <label>Email <input type="email" bind:value={email} required placeholder="you@example.com" autocomplete="email"></label>
  <label>Password <input type="password" bind:value={password} required minlength="8"></label>
  <label><input type="checkbox" bind:checked={remember}> Remember me</label>
  <button type="submit" disabled={!email || password.length < 8}>Sign in</button>
  <!-- a comment -->
</form>
