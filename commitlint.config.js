module.exports = {
  extends: ['@commitlint/config-conventional'],
  rules: {
    'scope-enum': [2, 'always', ['server', 'mobile', 'ha', 'ci', 'deps', 'docs', 'release', 'repo']],
    'scope-empty': [2, 'never'],
  },
};
