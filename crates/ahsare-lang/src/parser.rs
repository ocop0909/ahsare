//! Indentation- and colon-driven recursive-descent parser for bilingual Ahsare.

use crate::ast::*;
use crate::lexer::{lex_inline_expr, Keyword, StrPart, Token, TokenKind};
use crate::value::resolve_unit_name;
use crate::LangError;
use ahsare_ast::{CapabilityMask, DimVec};

/// Parses a slice of lexed [`Token`]s into a [`Program`].
pub fn parse(tokens: &[Token]) -> Result<Program, LangError> {
    let mut parser = Parser { tokens, pos: 0 };
    parser.parse_program()
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> &Token {
        self.tokens
            .get(self.pos)
            .unwrap_or_else(|| self.tokens.last().expect("lexer always emits Eof"))
    }

    fn peek_kind(&self) -> &TokenKind {
        &self.peek().kind
    }

    fn peek_n(&self, offset: usize) -> &TokenKind {
        self.tokens
            .get(self.pos + offset)
            .map(|t| &t.kind)
            .unwrap_or(&TokenKind::Eof)
    }

    fn line(&self) -> usize {
        self.peek().line
    }

    fn advance(&mut self) -> Token {
        let tok = self.peek().clone();
        if self.pos < self.tokens.len().saturating_sub(1) {
            self.pos += 1;
        }
        tok
    }

    fn is_eof(&self) -> bool {
        matches!(self.peek_kind(), TokenKind::Eof)
    }

    fn skip_newlines(&mut self) {
        while matches!(self.peek_kind(), TokenKind::Newline) {
            self.advance();
        }
    }

    fn consume_newline_or_eof(&mut self) -> Result<(), LangError> {
        match self.peek_kind() {
            TokenKind::Newline => {
                self.advance();
                Ok(())
            }
            TokenKind::Eof | TokenKind::Dedent => Ok(()),
            other => Err(LangError::ParseError {
                line: self.line(),
                msg: format!("Expected end of line, found {other:?}"),
            }),
        }
    }

    fn expect_ident(&mut self, ctx: &str) -> Result<String, LangError> {
        let line = self.line();
        match self.advance().kind {
            TokenKind::Ident(name) => Ok(name),
            other => Err(LangError::ParseError {
                line,
                msg: format!("Expected {ctx} identifier, found {other:?}"),
            }),
        }
    }

    fn expect_kind(&mut self, expected: &TokenKind, label: &str) -> Result<(), LangError> {
        let line = self.line();
        if self.peek_kind() == expected {
            self.advance();
            Ok(())
        } else {
            Err(LangError::ParseError {
                line,
                msg: format!("Expected `{label}`, found {:?}", self.peek_kind()),
            })
        }
    }

    fn match_kw(&mut self, kw: Keyword) -> bool {
        if matches!(self.peek_kind(), TokenKind::Kw(k) if *k == kw) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn parse_program(&mut self) -> Result<Program, LangError> {
        let mut globals = Vec::new();
        let mut functions = Vec::new();
        let mut views = Vec::new();
        let mut routes = Vec::new();

        self.skip_newlines();
        while !self.is_eof() {
            let line = self.line();
            match self.peek_kind() {
                TokenKind::Kw(Keyword::Sync) => {
                    self.advance();
                    let _ = self.match_kw(Keyword::Var) || self.match_kw(Keyword::Let);
                    globals.push(self.parse_global_var(true, line)?);
                }
                TokenKind::Kw(Keyword::Var) | TokenKind::Kw(Keyword::Let) => {
                    self.advance();
                    globals.push(self.parse_global_var(false, line)?);
                }
                TokenKind::Kw(Keyword::Fn) => {
                    functions.push(self.parse_fn_decl()?);
                }
                TokenKind::Kw(Keyword::View) => {
                    views.push(self.parse_view_decl()?);
                }
                TokenKind::Kw(Keyword::Route) => {
                    routes.push(self.parse_route_decl()?);
                }
                other => {
                    return Err(LangError::ParseError {
                        line,
                        msg: format!("Unexpected top-level token {other:?}"),
                    });
                }
            }
            self.skip_newlines();
        }

        Ok(Program {
            globals,
            functions,
            views,
            routes,
        })
    }

    fn parse_global_var(&mut self, is_sync: bool, line: usize) -> Result<GlobalVarDecl, LangError> {
        let name = self.expect_ident("variable")?;
        let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
            self.advance();
            Some(self.parse_type_ann()?)
        } else {
            None
        };
        self.expect_kind(&TokenKind::Eq, "=")?;
        let init = self.parse_expr()?;
        self.consume_newline_or_eof()?;
        Ok(GlobalVarDecl {
            name,
            is_sync,
            ty,
            init,
            line,
        })
    }

    fn parse_type_ann(&mut self) -> Result<TypeAnn, LangError> {
        let line = self.line();
        if self.match_kw(Keyword::Secret) {
            self.expect_kind(&TokenKind::LParen, "(")?;
            let inner = self.parse_type_ann()?;
            self.expect_kind(&TokenKind::RParen, ")")?;
            return Ok(TypeAnn::Secret(Box::new(inner)));
        }
        if matches!(self.peek_kind(), TokenKind::LParen) {
            self.advance();
            self.expect_kind(&TokenKind::RParen, ")")?;
            return Ok(TypeAnn::Unit);
        }
        let name = self.expect_ident("type")?;
        match name.as_str() {
            "Int" | "Int64" | "i64" | "Tam" => Ok(TypeAnn::Int64),
            "Float" | "Float64" | "f64" | "Ondalık" => Ok(TypeAnn::Float64),
            "Bool" | "bool" | "Mantık" => Ok(TypeAnn::Bool),
            "Str" | "String" | "Metin" => Ok(TypeAnn::Str),
            "Unit" | "Birim" => Ok(TypeAnn::Unit),
            other => {
                if let Some((dim, _)) = resolve_unit_name(other) {
                    Ok(TypeAnn::Qty(dim))
                } else {
                    Err(LangError::ParseError {
                        line,
                        msg: format!("Unknown type annotation `{other}`"),
                    })
                }
            }
        }
    }

    fn parse_fn_decl(&mut self) -> Result<FnDecl, LangError> {
        let line = self.line();
        self.advance(); // fn / işlev
        let name = self.expect_ident("function")?;
        self.expect_kind(&TokenKind::LParen, "(")?;

        let mut params = Vec::new();
        while !matches!(self.peek_kind(), TokenKind::RParen) {
            let p_name = self.expect_ident("parameter")?;
            let p_ty = if matches!(self.peek_kind(), TokenKind::Colon) {
                self.advance();
                Some(self.parse_type_ann()?)
            } else {
                None
            };
            params.push(ParamDecl {
                name: p_name,
                ty: p_ty,
            });
            if matches!(self.peek_kind(), TokenKind::Comma) {
                self.advance();
            } else {
                break;
            }
        }
        self.expect_kind(&TokenKind::RParen, ")")?;

        let return_type = if matches!(self.peek_kind(), TokenKind::Arrow) {
            self.advance();
            Some(self.parse_type_ann()?)
        } else {
            None
        };

        let mut capabilities = CapabilityMask::PURE;
        if self.match_kw(Keyword::Uses) {
            loop {
                let cap_line = self.line();
                let cap_name = self.expect_ident("capability")?;
                capabilities |= parse_capability(&cap_name, cap_line)?;
                if matches!(self.peek_kind(), TokenKind::Comma) {
                    self.advance();
                } else {
                    break;
                }
            }
        }

        self.expect_kind(&TokenKind::Colon, ":")?;
        let body = self.parse_stmt_block()?;

        Ok(FnDecl {
            name,
            params,
            return_type,
            capabilities,
            body,
            line,
        })
    }

    fn parse_view_decl(&mut self) -> Result<ViewDecl, LangError> {
        let line = self.line();
        self.advance(); // view / ekran
        let name = self.expect_ident("view")?;
        if matches!(self.peek_kind(), TokenKind::LParen) {
            self.advance();
            self.expect_kind(&TokenKind::RParen, ")")?;
        }
        self.expect_kind(&TokenKind::Colon, ":")?;
        let body = self.parse_ui_block()?;
        Ok(ViewDecl { name, body, line })
    }

    fn parse_route_decl(&mut self) -> Result<RouteDecl, LangError> {
        let line = self.line();
        self.advance(); // route / rota
        let method = self.expect_ident("HTTP method")?.to_ascii_uppercase();
        let path_line = self.line();
        let path = match self.advance().kind {
            TokenKind::Str(parts) => extract_literal_string(&parts, path_line)?,
            other => {
                return Err(LangError::ParseError {
                    line: path_line,
                    msg: format!("Expected route path string, found {other:?}"),
                });
            }
        };
        self.expect_kind(&TokenKind::Colon, ":")?;
        let body = self.parse_stmt_block()?;
        Ok(RouteDecl {
            method,
            path,
            body,
            line,
        })
    }

    fn parse_stmt_block(&mut self) -> Result<Vec<Stmt>, LangError> {
        if !matches!(self.peek_kind(), TokenKind::Newline) {
            let single = self.parse_stmt()?;
            return Ok(vec![single]);
        }
        self.skip_newlines();
        self.expect_kind(&TokenKind::Indent, "indented block")?;
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            stmts.push(self.parse_stmt()?);
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        Ok(stmts)
    }

    fn parse_stmt(&mut self) -> Result<Stmt, LangError> {
        let line = self.line();
        match self.peek_kind() {
            TokenKind::Kw(Keyword::Let) | TokenKind::Kw(Keyword::Var) => {
                self.advance();
                let name = self.expect_ident("variable")?;
                let ty = if matches!(self.peek_kind(), TokenKind::Colon) {
                    self.advance();
                    Some(self.parse_type_ann()?)
                } else {
                    None
                };
                self.expect_kind(&TokenKind::Eq, "=")?;
                let value = self.parse_expr()?;
                self.consume_newline_or_eof()?;
                Ok(Stmt::Let {
                    name,
                    ty,
                    value,
                    line,
                })
            }
            TokenKind::Kw(Keyword::If) => self.parse_if_stmt(),
            TokenKind::Kw(Keyword::While) => {
                self.advance();
                let cond = self.parse_expr()?;
                self.expect_kind(&TokenKind::Colon, ":")?;
                let body = self.parse_stmt_block()?;
                Ok(Stmt::While { cond, body, line })
            }
            TokenKind::Kw(Keyword::Return) => {
                self.advance();
                let value = if matches!(
                    self.peek_kind(),
                    TokenKind::Newline | TokenKind::Dedent | TokenKind::Eof
                ) {
                    None
                } else {
                    Some(self.parse_expr()?)
                };
                self.consume_newline_or_eof()?;
                Ok(Stmt::Return { value, line })
            }
            TokenKind::Ident(_)
                if matches!(
                    self.peek_n(1),
                    TokenKind::Eq | TokenKind::PlusEq | TokenKind::MinusEq
                ) =>
            {
                let name = self.expect_ident("variable")?;
                let stmt = match self.advance().kind {
                    TokenKind::Eq => Stmt::Assign {
                        name,
                        value: self.parse_expr()?,
                        line,
                    },
                    TokenKind::PlusEq => Stmt::CompoundAssign {
                        name,
                        op: CompoundOp::AddAssign,
                        value: self.parse_expr()?,
                        line,
                    },
                    TokenKind::MinusEq => Stmt::CompoundAssign {
                        name,
                        op: CompoundOp::SubAssign,
                        value: self.parse_expr()?,
                        line,
                    },
                    _ => unreachable!(),
                };
                self.consume_newline_or_eof()?;
                Ok(stmt)
            }
            _ => {
                let expr = self.parse_expr()?;
                self.consume_newline_or_eof()?;
                Ok(Stmt::Expr { expr, line })
            }
        }
    }

    fn parse_if_stmt(&mut self) -> Result<Stmt, LangError> {
        let line = self.line();
        self.advance(); // if / eğer
        let cond = self.parse_expr()?;
        self.expect_kind(&TokenKind::Colon, ":")?;
        let then_body = self.parse_stmt_block()?;
        self.skip_newlines();

        let else_body = if self.match_kw(Keyword::Else) {
            if matches!(self.peek_kind(), TokenKind::Kw(Keyword::If)) {
                vec![self.parse_if_stmt()?]
            } else {
                self.expect_kind(&TokenKind::Colon, ":")?;
                self.parse_stmt_block()?
            }
        } else {
            Vec::new()
        };

        Ok(Stmt::If {
            cond,
            then_body,
            else_body,
            line,
        })
    }

    fn parse_ui_block(&mut self) -> Result<Vec<UiStmt>, LangError> {
        if !matches!(self.peek_kind(), TokenKind::Newline) {
            let single = self.parse_ui_stmt()?;
            return Ok(vec![single]);
        }
        self.skip_newlines();
        self.expect_kind(&TokenKind::Indent, "indented view block")?;
        let mut stmts = Vec::new();
        self.skip_newlines();
        while !matches!(self.peek_kind(), TokenKind::Dedent | TokenKind::Eof) {
            stmts.push(self.parse_ui_stmt()?);
            self.skip_newlines();
        }
        if matches!(self.peek_kind(), TokenKind::Dedent) {
            self.advance();
        }
        Ok(stmts)
    }

    fn parse_ui_stmt(&mut self) -> Result<UiStmt, LangError> {
        let line = self.line();
        if matches!(self.peek_kind(), TokenKind::Kw(Keyword::If)) {
            return self.parse_ui_if();
        }
        if matches!(
            self.peek_kind(),
            TokenKind::Kw(Keyword::Let) | TokenKind::Kw(Keyword::Var)
        ) {
            return Ok(UiStmt::Stmt(self.parse_stmt()?));
        }

        if let TokenKind::Ident(name) = self.peek_kind().clone() {
            match name.as_str() {
                "Card" | "VStack" | "HStack" => {
                    self.advance();
                    if matches!(self.peek_kind(), TokenKind::LParen) {
                        self.advance();
                        while !matches!(self.peek_kind(), TokenKind::RParen | TokenKind::Eof) {
                            let _ = self.parse_expr()?;
                            if matches!(self.peek_kind(), TokenKind::Comma) {
                                self.advance();
                            } else {
                                break;
                            }
                        }
                        self.expect_kind(&TokenKind::RParen, ")")?;
                    }
                    self.expect_kind(&TokenKind::Colon, ":")?;
                    let children = self.parse_ui_block()?;
                    return Ok(UiStmt::Container {
                        kind: name,
                        children,
                        line,
                    });
                }
                "Title" => {
                    self.advance();
                    self.expect_kind(&TokenKind::LParen, "(")?;
                    let expr = self.parse_expr()?;
                    self.expect_kind(&TokenKind::RParen, ")")?;
                    self.consume_newline_or_eof()?;
                    return Ok(UiStmt::Title { expr, line });
                }
                "Text" => {
                    self.advance();
                    self.expect_kind(&TokenKind::LParen, "(")?;
                    let expr = self.parse_expr()?;
                    self.expect_kind(&TokenKind::RParen, ")")?;
                    self.consume_newline_or_eof()?;
                    return Ok(UiStmt::Text { expr, line });
                }
                "Badge" => {
                    self.advance();
                    self.expect_kind(&TokenKind::LParen, "(")?;
                    let expr = self.parse_expr()?;
                    self.expect_kind(&TokenKind::RParen, ")")?;
                    self.consume_newline_or_eof()?;
                    return Ok(UiStmt::Badge { expr, line });
                }
                "Button" => {
                    self.advance();
                    self.expect_kind(&TokenKind::LParen, "(")?;
                    let label = self.parse_expr()?;
                    let action = if matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                        let act = self.parse_button_action()?;
                        self.expect_kind(&TokenKind::RParen, ")")?;
                        self.consume_newline_or_eof()?;
                        act
                    } else {
                        self.expect_kind(&TokenKind::RParen, ")")?;
                        self.expect_kind(&TokenKind::Colon, ":")?;
                        let stmts = self.parse_stmt_block()?;
                        ButtonAction::Stmts(stmts)
                    };
                    return Ok(UiStmt::Button {
                        label,
                        action,
                        line,
                    });
                }
                "Slider" => {
                    self.advance();
                    self.expect_kind(&TokenKind::LParen, "(")?;
                    let label = self.parse_expr()?;
                    self.expect_kind(&TokenKind::Comma, ",")?;
                    let var_name = self.expect_ident("slider variable")?;
                    self.expect_kind(&TokenKind::Comma, ",")?;
                    let min = self.parse_expr()?;
                    if matches!(self.peek_kind(), TokenKind::DotDot) {
                        self.advance();
                    } else {
                        self.expect_kind(&TokenKind::Comma, "..")?;
                    }
                    let max = self.parse_expr()?;
                    self.expect_kind(&TokenKind::RParen, ")")?;
                    self.consume_newline_or_eof()?;
                    return Ok(UiStmt::Slider {
                        label,
                        var_name,
                        min,
                        max,
                        line,
                    });
                }
                "Progress" => {
                    self.advance();
                    self.expect_kind(&TokenKind::LParen, "(")?;
                    let label = self.parse_expr()?;
                    self.expect_kind(&TokenKind::Comma, ",")?;
                    let value = self.parse_expr()?;
                    self.expect_kind(&TokenKind::Comma, ",")?;
                    let max = self.parse_expr()?;
                    self.expect_kind(&TokenKind::RParen, ")")?;
                    self.consume_newline_or_eof()?;
                    return Ok(UiStmt::Progress {
                        label,
                        value,
                        max,
                        line,
                    });
                }
                _ => {}
            }
        }

        Ok(UiStmt::Stmt(self.parse_stmt()?))
    }

    fn parse_ui_if(&mut self) -> Result<UiStmt, LangError> {
        let line = self.line();
        self.advance(); // if / eğer
        let cond = self.parse_expr()?;
        self.expect_kind(&TokenKind::Colon, ":")?;
        let then_body = self.parse_ui_block()?;
        self.skip_newlines();

        let else_body = if self.match_kw(Keyword::Else) {
            if matches!(self.peek_kind(), TokenKind::Kw(Keyword::If)) {
                vec![self.parse_ui_if()?]
            } else {
                self.expect_kind(&TokenKind::Colon, ":")?;
                self.parse_ui_block()?
            }
        } else {
            Vec::new()
        };

        Ok(UiStmt::If {
            cond,
            then_body,
            else_body,
            line,
        })
    }

    fn parse_button_action(&mut self) -> Result<ButtonAction, LangError> {
        if matches!(self.peek_kind(), TokenKind::PipePipe) {
            self.advance();
        } else if matches!(self.peek_kind(), TokenKind::Ident(s) if s == "do")
            && matches!(self.peek_n(1), TokenKind::Colon)
        {
            self.advance();
            self.advance();
        }
        let stmt = self.parse_inline_action_stmt()?;
        Ok(ButtonAction::Stmts(vec![stmt]))
    }

    fn parse_inline_action_stmt(&mut self) -> Result<Stmt, LangError> {
        let line = self.line();
        if matches!(self.peek_kind(), TokenKind::Ident(_))
            && matches!(
                self.peek_n(1),
                TokenKind::Eq | TokenKind::PlusEq | TokenKind::MinusEq
            )
        {
            let name = self.expect_ident("variable")?;
            return match self.advance().kind {
                TokenKind::Eq => Ok(Stmt::Assign {
                    name,
                    value: self.parse_expr()?,
                    line,
                }),
                TokenKind::PlusEq => Ok(Stmt::CompoundAssign {
                    name,
                    op: CompoundOp::AddAssign,
                    value: self.parse_expr()?,
                    line,
                }),
                TokenKind::MinusEq => Ok(Stmt::CompoundAssign {
                    name,
                    op: CompoundOp::SubAssign,
                    value: self.parse_expr()?,
                    line,
                }),
                _ => unreachable!(),
            };
        }
        let expr = self.parse_expr()?;
        Ok(Stmt::Expr { expr, line })
    }

    fn parse_expr(&mut self) -> Result<Expr, LangError> {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Result<Expr, LangError> {
        let mut left = self.parse_and()?;
        while matches!(
            self.peek_kind(),
            TokenKind::Kw(Keyword::Or) | TokenKind::PipePipe
        ) {
            let line = self.line();
            self.advance();
            let right = self.parse_and()?;
            left = Expr::Binary {
                op: BinOp::Or,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        Ok(left)
    }

    fn parse_and(&mut self) -> Result<Expr, LangError> {
        let mut left = self.parse_cmp()?;
        while matches!(
            self.peek_kind(),
            TokenKind::Kw(Keyword::And) | TokenKind::AmpAmp
        ) {
            let line = self.line();
            self.advance();
            let right = self.parse_cmp()?;
            left = Expr::Binary {
                op: BinOp::And,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        Ok(left)
    }

    fn parse_cmp(&mut self) -> Result<Expr, LangError> {
        let mut left = self.parse_add()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::EqEq => BinOp::Eq,
                TokenKind::BangEq => BinOp::Ne,
                TokenKind::Lt => BinOp::Lt,
                TokenKind::Le => BinOp::Le,
                TokenKind::Gt => BinOp::Gt,
                TokenKind::Ge => BinOp::Ge,
                _ => break,
            };
            let line = self.line();
            self.advance();
            let right = self.parse_add()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        Ok(left)
    }

    fn parse_add(&mut self) -> Result<Expr, LangError> {
        let mut left = self.parse_mul()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Plus => BinOp::Add,
                TokenKind::Minus => BinOp::Sub,
                _ => break,
            };
            let line = self.line();
            self.advance();
            let right = self.parse_mul()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        Ok(left)
    }

    fn parse_mul(&mut self) -> Result<Expr, LangError> {
        let mut left = self.parse_unary()?;
        loop {
            let op = match self.peek_kind() {
                TokenKind::Star => BinOp::Mul,
                TokenKind::Slash => BinOp::Div,
                TokenKind::Percent => BinOp::Rem,
                _ => break,
            };
            let line = self.line();
            self.advance();
            let right = self.parse_unary()?;
            left = Expr::Binary {
                op,
                left: Box::new(left),
                right: Box::new(right),
                line,
            };
        }
        Ok(left)
    }

    fn parse_unary(&mut self) -> Result<Expr, LangError> {
        let line = self.line();
        match self.peek_kind() {
            TokenKind::Minus => {
                self.advance();
                let expr = self.parse_unary()?;
                Ok(Expr::Unary {
                    op: UnaryOp::Neg,
                    expr: Box::new(expr),
                    line,
                })
            }
            TokenKind::Kw(Keyword::Not) | TokenKind::Bang => {
                self.advance();
                let expr = self.parse_unary()?;
                Ok(Expr::Unary {
                    op: UnaryOp::Not,
                    expr: Box::new(expr),
                    line,
                })
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Expr, LangError> {
        let tok = self.advance();
        let line = tok.line;
        match tok.kind {
            TokenKind::Int(n) => {
                if let Some((dim, label)) = self.try_consume_unit_suffix() {
                    Ok(Expr::QtyLit {
                        raw: n as f64,
                        dim,
                        label,
                        line,
                    })
                } else {
                    Ok(Expr::IntLit(n, line))
                }
            }
            TokenKind::Float(f) => {
                if let Some((dim, label)) = self.try_consume_unit_suffix() {
                    Ok(Expr::QtyLit {
                        raw: f,
                        dim,
                        label,
                        line,
                    })
                } else {
                    Ok(Expr::FloatLit(f, line))
                }
            }
            TokenKind::Kw(Keyword::True) => Ok(Expr::BoolLit(true, line)),
            TokenKind::Kw(Keyword::False) => Ok(Expr::BoolLit(false, line)),
            TokenKind::Str(parts) => self.build_str_expr(parts, line),
            TokenKind::Kw(Keyword::Secret) => {
                self.expect_kind(&TokenKind::LParen, "(")?;
                let inner = self.parse_expr()?;
                self.expect_kind(&TokenKind::RParen, ")")?;
                Ok(Expr::Secret {
                    expr: Box::new(inner),
                    line,
                })
            }
            TokenKind::Kw(Keyword::Print) => {
                self.expect_kind(&TokenKind::LParen, "(")?;
                let mut args = Vec::new();
                while !matches!(self.peek_kind(), TokenKind::RParen) {
                    args.push(self.parse_expr()?);
                    if matches!(self.peek_kind(), TokenKind::Comma) {
                        self.advance();
                    } else {
                        break;
                    }
                }
                self.expect_kind(&TokenKind::RParen, ")")?;
                Ok(Expr::Print { args, line })
            }
            TokenKind::Ident(name) => {
                if matches!(self.peek_kind(), TokenKind::LParen) {
                    self.advance();
                    let mut args = Vec::new();
                    while !matches!(self.peek_kind(), TokenKind::RParen) {
                        args.push(self.parse_expr()?);
                        if matches!(self.peek_kind(), TokenKind::Comma) {
                            self.advance();
                        } else {
                            break;
                        }
                    }
                    self.expect_kind(&TokenKind::RParen, ")")?;
                    Ok(Expr::Call { name, args, line })
                } else {
                    Ok(Expr::Var(name, line))
                }
            }
            TokenKind::LParen => {
                if matches!(self.peek_kind(), TokenKind::RParen) {
                    self.advance();
                    return Ok(Expr::UnitLit(line));
                }
                let expr = self.parse_expr()?;
                self.expect_kind(&TokenKind::RParen, ")")?;
                Ok(expr)
            }
            other => Err(LangError::ParseError {
                line,
                msg: format!("Unexpected token in expression: {other:?}"),
            }),
        }
    }

    fn try_consume_unit_suffix(&mut self) -> Option<(DimVec, String)> {
        if let TokenKind::Ident(ident) = self.peek_kind() {
            if let Some((dim, _canonical)) = resolve_unit_name(ident) {
                let label = ident.clone();
                self.advance();
                return Some((dim, label));
            }
        }
        None
    }

    fn build_str_expr(&self, parts: Vec<StrPart>, line: usize) -> Result<Expr, LangError> {
        if parts.is_empty() {
            return Ok(Expr::StrLit(String::new(), line));
        }
        if parts.len() == 1 {
            if let StrPart::Lit(s) = &parts[0] {
                return Ok(Expr::StrLit(s.clone(), line));
            }
        }
        let mut interp_parts = Vec::with_capacity(parts.len());
        for part in parts {
            match part {
                StrPart::Lit(s) => interp_parts.push(InterpPart::Lit(s)),
                StrPart::Expr { src, line: expr_line } => {
                    if src.trim().is_empty() {
                        return Err(LangError::ParseError {
                            line: expr_line,
                            msg: "Empty `{}` interpolation in string".into(),
                        });
                    }
                    let toks = lex_inline_expr(&src, expr_line)?;
                    let mut sub_parser = Parser {
                        tokens: &toks,
                        pos: 0,
                    };
                    let expr = sub_parser.parse_expr()?;
                    if !sub_parser.is_eof() {
                        return Err(LangError::ParseError {
                            line: expr_line,
                            msg: format!(
                                "Unexpected trailing token {:?} in string interpolation",
                                sub_parser.peek_kind()
                            ),
                        });
                    }
                    interp_parts.push(InterpPart::Expr(expr));
                }
            }
        }
        Ok(Expr::StrInterp(interp_parts, line))
    }
}

fn extract_literal_string(parts: &[StrPart], line: usize) -> Result<String, LangError> {
    if parts.is_empty() {
        return Ok(String::new());
    }
    if parts.len() == 1 {
        if let StrPart::Lit(s) = &parts[0] {
            return Ok(s.clone());
        }
    }
    Err(LangError::ParseError {
        line,
        msg: "Route path cannot contain `{...}` interpolation".into(),
    })
}

fn parse_capability(name: &str, line: usize) -> Result<CapabilityMask, LangError> {
    match name.to_ascii_uppercase().as_str() {
        "PURE" | "SAF" => Ok(CapabilityMask::PURE),
        "NET" | "AG" | "AĞ" => Ok(CapabilityMask::NET),
        "FS" | "DOSYA" => Ok(CapabilityMask::FS),
        "CLOCK" | "SAAT" => Ok(CapabilityMask::CLOCK),
        "DB" | "VERITABANI" | "VERİTABANI" => Ok(CapabilityMask::DB),
        "ENCLAVE" => Ok(CapabilityMask::ENCLAVE),
        "ACCEL" => Ok(CapabilityMask::ACCEL),
        "QUANTUM" | "KUANTUM" => Ok(CapabilityMask::QUANTUM),
        "MESH" => Ok(CapabilityMask::MESH),
        _ => Err(LangError::ParseError {
            line,
            msg: format!("Unknown capability `{name}`"),
        }),
    }
}
