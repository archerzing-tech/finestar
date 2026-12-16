interface Props {
  title: string;
  text: string;
}

export default function Placeholder({ title, text }: Props) {
  return (
    <section className="screen">
      <div className="pagehead">
        <h1>{title}</h1>
      </div>
      <div className="placeholder">{text}</div>
    </section>
  );
}
