# Сравнение с Go SDK

[Каталог Rust](typed-0.1.md) считает пары из версии REST и имени метода. Для фиксированного [снимка Go](https://github.com/bitrix24/b24gosdk/tree/235c4a7eee983b3f07813e97262612475a997839) совпадают 18 методов. Поведение проверяется на [общих локальных ответах](../tools/parity/contracts.json). Новые версии Go SDK требуют отдельного сравнения.

Выполните из корня Git-репозитория Rust SDK. Путь должен указывать на локальную копию Go SDK с указанным коммитом.

```sh
python3 -B tools/test_typed_coverage.py
python3 -B tools/typed_coverage.py --go ../b24-gosdk --go-ref 235c4a7
```
