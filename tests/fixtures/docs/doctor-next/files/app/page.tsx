export default function Page({ items }: { items: string[] }) {
  return (
    <main>
      <img src="/cart.png" alt="Your cart" />
      <ul>
        {items.map((item, index) => (
          <li key={index}>{item}</li>
        ))}
      </ul>
    </main>
  );
}
