use gpui::{prelude::*, *};
use editor::Editor;
use std::{ops::Range,path::PathBuf,fs};
mod input;
mod paint;
mod chrome;
#[allow(dead_code)]
mod prefs;
#[allow(dead_code)]
mod storage;
#[allow(dead_code)]
mod studio;
#[allow(dead_code)]
#[path = "control/mod.rs"]
mod control;

struct Row {
    start:usize,
    origin:Point<Pixels>,
    height:Pixels,
    line:WrappedLine,
}

struct Page {
    doc:Editor,
    path:Option<PathBuf>,
    focus:FocusHandle,
    rows:Vec<Row>,
    mark:Option<Range<usize>>,
    anchor:Option<usize>,
    hover:Option<usize>,
    offset:f32,
    limit:f32,
    font_size:f32,
    width:f32,
    read:bool,
    dark:bool,
    message:String,
}
impl Page {
    fn hit(&self,p:Point<Pixels>)->usize {
        let Some(row)=self.rows.iter().rev().find(|r|r.origin.y<=p.y) else{return 0};
        let i=row.line.closest_index_for_position(p-row.origin,row.height).unwrap_or_else(|i|i);
        self.doc.text().floor_char_boundary(row.start+i)
    }
    fn position(&self,i:usize)->Option<Point<Pixels>>{
        let row=self.rows.iter().rev().find(|r|r.start<=i)?;
        Some(row.origin+row.line.position_for_index(i-row.start,row.height)?)
    }
    fn go(&mut self,i:usize,extend:bool){
        let a=if extend{*self.anchor.get_or_insert(self.doc.selection().start)}else{self.anchor=None;i};
        self.doc.select(a.min(i)..a.max(i));
    }
    fn save(&mut self){
        let Some(path)=&self.path else{self.message="Open a file path to save this draft".into();return};
        self.message=match fs::write(path,self.doc.encode()){
            Ok(())=>"Saved".into(),Err(e)=>e.to_string()
        };
    }
    fn key(&mut self,e:&KeyDownEvent,w:&mut Window,cx:&mut Context<Self>){
        if self.mark.is_some(){return}
        let m=e.keystroke.modifiers;
        let k=e.keystroke.key.as_str();
        let r=self.doc.selection();
        let i=if self.anchor==Some(r.end){r.start}else{r.end};
        let s=self.doc.text();
        let left=s[..i].char_indices().next_back().map_or(0,|(x,_)|x);
        let right=s[i..].chars().next().map_or(i,|c|i+c.len_utf8());
        self.message.clear();
        match (m.platform,m.control,k){
            (true,_,"a")=>self.doc.select(0..s.len()),
            (true,_,"s")=>self.save(),
            (true,_,"z")=>{if m.shift{self.doc.redo();}else{self.doc.undo();}},
            (true,_,"c"|"x")=>{
                cx.write_to_clipboard(ClipboardItem::new_string(s[r].into()));
                if k=="x"{self.replace(None,"")}
            }
            (true,_,"v")=>if let Some(text)=cx.read_from_clipboard().and_then(|c|c.text()){self.replace(None,&text)},
            (true,_,"="|"+")=>self.font_size=(self.font_size+1.).min(48.),
            (true,_,"-")=>self.font_size=(self.font_size-1.).max(12.),
            (true,_,"0")=>self.font_size=20.,
            (_,true,"r") if m.shift=>self.read=!self.read,
            (_,true,"n"|"p")=>{if !self.doc.cycle(if k=="n"{1}else{-1}){self.vertical(i,k=="n",m.shift)}},
            (false,false,"left"|"right"|"up"|"down")=>{
                let forward=matches!(k,"right"|"down");
                if let Some(h)=self.hover{
                    self.doc.select(h..h);
                    if self.doc.cycle(if forward{1}else{-1}){
                        self.hover=Some(self.doc.selection().start);
                        cx.notify();cx.stop_propagation();return
                    }
                    self.doc.select(r.clone());
                }
                if k=="up"||k=="down"{self.vertical(i,forward,m.shift)}
                else if !m.shift&&!r.is_empty(){self.go(if forward{r.end}else{r.start},false)}
                else{self.go(if forward{right}else{left},m.shift)}
            }
            (false,false,"backspace"|"delete")=>{
                if r.is_empty(){self.doc.select(if k=="delete"{i..right}else{left..i})}
                self.replace(None,"")
            }
            (false,false,"enter")=>self.replace(None,"\n"),
            (false,false,"tab")=>self.replace(None,"\t"),
            _=>return,
        }
        self.hover=None;
        w.prevent_default();
        cx.stop_propagation();
        cx.notify();
    }
    fn vertical(&mut self,i:usize,down:bool,extend:bool){
        if let Some(mut p)=self.position(i){
            p.y+=px(if down{self.font_size*1.9}else{-self.font_size*0.9});
            self.go(self.hit(p),extend);
        }
    }
}

impl Render for Page{
    fn render(&mut self,_:&mut Window,cx:&mut Context<Self>)->impl IntoElement{
        let page=cx.entity();
        let words=self.doc.text().split_whitespace().filter(|s|*s!="#").count();
        div().relative().size_full().overflow_hidden().track_focus(&self.focus)
            .bg(rgb(if self.dark{0x050a1c}else{0xfffcf6}))
            .on_key_down(cx.listener(Self::key))
            .on_scroll_wheel(cx.listener(|this,e:&ScrollWheelEvent,_,cx|{
                this.offset=(this.offset-f32::from(e.delta.pixel_delta(px(36.)).y)).clamp(0.,this.limit);
                cx.notify();
            }))
            .child(div().size_full().cursor_text()
                .on_mouse_down(MouseButton::Left,cx.listener(|this,e:&MouseDownEvent,w,cx|{
                    this.focus.focus(w,cx);
                    let i=this.hit(e.position);
                    this.go(i,e.modifiers.shift);
                    this.anchor.get_or_insert(i);
                    cx.notify();
                }))
                .on_mouse_move(cx.listener(|this,e:&MouseMoveEvent,_,cx|{
                    let i=this.hit(e.position);
                    if e.dragging(){this.go(i,true);cx.notify()}else{this.hover=Some(i)}
                }))
                .child(canvas(|_,_,_|(),move|b,_,w,cx|{
                    let focus=page.read(cx).focus.clone();
                    w.handle_input(&focus,ElementInputHandler::new(b,page.clone()),cx);
                    page.update(cx,|this,cx|this.paint(b,w,cx));
                }).size_full()))
            .child(div().absolute().top_0().left_0().w_full().child(chrome::toolbar(self.dark,self.read,words)))
            .child(div().absolute().top_0().left_0().w(px(140.)).h(px(48.)).cursor_pointer()
                .on_mouse_down(MouseButton::Left,cx.listener(|this,_,_,cx|{this.read=!this.read;cx.notify()})))
            .child(div().absolute().bottom_2().left_2().text_color(rgb(0x817cd4)).child(self.message.clone()))
    }
}

fn main() {
    let mut args=std::env::args_os().skip(1).peekable();
    let smoke=if args.peek().is_some_and(|a|a=="--smoke"){args.next();Some(PathBuf::from(args.next().expect("expected PNG path")))}else{None};
    let path=args.next().map(PathBuf::from);
    let doc=match &path{
        Some(p)=>match fs::read_to_string(p){
            Ok(s)=>Editor::decode(&s),
            Err(e) if e.kind()==std::io::ErrorKind::NotFound=>Editor::new(String::new()),
            Err(e)=>{eprintln!("{}: {e}",p.display());std::process::exit(1)}
        },
        None=>Editor::decode(include_str!("welcome.md"))
    };
    gpui_platform::application().run(move|cx|{
        let bounds=Bounds::centered(None,size(px(1000.),px(760.)),cx);
        let handle=cx.open_window(WindowOptions{
            window_bounds:Some(WindowBounds::Windowed(bounds)),show:smoke.is_none(),
            titlebar:Some(TitlebarOptions{appears_transparent:true,..Default::default()}),..Default::default()
        },move|w,cx|cx.new(|cx|{
            let focus=cx.focus_handle();
            focus.focus(w,cx);
            Page{doc,path,focus,rows:vec![],mark:None,anchor:None,hover:None,offset:0.,limit:0.,font_size:20.,width:780.,read:true,dark:true,message:String::new()}
        })).expect("open Thought Box");
        if let Some(out)=smoke{
            handle.update(cx,|_,w,cx|w.render_offscreen(cx).expect("render").save(out).expect("save PNG")).expect("capture window");
            cx.quit();
        }else{
            cx.on_window_closed(|cx|if cx.windows().is_empty(){cx.quit()}).detach();
            cx.activate(true);
        }
    });
}
