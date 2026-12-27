import '@testing-library/jest-dom/vitest';

// jsdom has no layout, so it leaves these out.
Element.prototype.scrollIntoView = () => undefined;
Element.prototype.scrollTo = () => undefined;
