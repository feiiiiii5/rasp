<script lang="ts">
import { flip } from 'svelte/animate'
import Item from './Item.svelte'
let { todos = [], onToggle }: { todos: { id: number; text: string; done: boolean }[]; onToggle: (id: number) => void } = $props()
let filter = $state('all')
const visible = $derived(todos.filter(t => filter === 'all' || (filter === 'done' ? t.done : !t.done)))
</script>

<section class="todos" class:empty={visible.length===0}>
<h2>Todos ({visible.length})</h2>
{#each visible as todo, i (todo.id)}
<div animate:flip={{duration:200}} style:opacity={todo.done ? 0.5 : 1} style:--index={i}>
<Item {todo} on:toggle={() => onToggle(todo.id)} bind:checked={todo.done}/>
</div>
{:else}
<p>Nothing to do</p>
{/each}
<select bind:value={filter}><option value="all">All</option><option value="done">Done</option><option value="open">Open</option></select>
</section>

<style>
.todos{display:grid;gap:.5rem}
.empty{opacity:.6}
</style>
