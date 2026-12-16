<template>
<div class="card" :class="{active:isActive}"><h2 v-if="title">{{title}}</h2>
<button @click="toggle" :disabled="loading">{{ isActive?'Hide':'Show' }}</button>
<ul><li v-for="item in items" :key="item.id">{{item.label}}</li></ul></div>
</template>

<script setup lang="ts">
import {ref,computed} from 'vue'
const props=defineProps<{title?:string,items:{id:number,label:string}[]}>()
const isActive=ref(false),loading=ref(false)
const count=computed(()=>props.items.length)
function toggle(){isActive.value=!isActive.value}
</script>

<style scoped>
.card{padding:8px}
.active{border-color:blue}
</style>
