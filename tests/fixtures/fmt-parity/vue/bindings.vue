<template>
  <div>
    <button @click="  count   +=   1;  "></button>
    <button @click="  submit;  "></button>
    <template slot-scope="     {row   }">{{ row }}</template>
    <span :title="label // shown on hover"></span>
  </div>
</template>

<script setup="     {row   }"></script>

<style vars="{color:{main}}"></style>
