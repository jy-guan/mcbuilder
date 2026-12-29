/** A number with its interval, if it has one, on a line of its own. */
export function TwoLines({ text }: { text: string }) {
  const at = text.indexOf(' (');
  if (at < 0) return text;
  return (
    <>
      {text.slice(0, at)} <span className="bounds">{text.slice(at + 1)}</span>
    </>
  );
}
