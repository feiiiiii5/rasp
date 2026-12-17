<template>
  <div class="allowed">{{value | formatCurrencyWithLongName("usd", precision) | uppercaseEverything | trimTrailingZeros}}</div>
  <div :title='value | formatCurrencyWithLongName("usd", precision) | uppercaseEverything | trimTrailingZeros'></div>
  <div v-if='flags | someVeryLongBitwiseOperandName("x", y) | anotherBitwiseOperandName | third'></div>
</template>
