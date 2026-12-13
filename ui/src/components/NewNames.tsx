/** One new name per line. A long list keeps the first six and unfolds the rest. */
export function NewNames({ names }: { names: string[] }) {
  const short = names.length <= 8;
  const first = short ? names : names.slice(0, 6);
  const rest = short ? [] : names.slice(6);
  return (
    <>
      <ul className="reveal-lineage__names">
        {first.map((name) => (
          <li key={name}>{name}</li>
        ))}
      </ul>
      {rest.length > 0 ? (
        <details className="reveal-lineage__more">
          <summary>Show all {names.length} names</summary>
          <ul className="reveal-lineage__names">
            {rest.map((name) => (
              <li key={name}>{name}</li>
            ))}
          </ul>
        </details>
      ) : null}
    </>
  );
}
