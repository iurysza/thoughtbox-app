use super::*;

pub fn fonts(cx:&mut App){
    let fonts:&[&'static [u8]]=&[
        include_bytes!("../assets/fonts/IBMPlexMono-Regular.ttf"),
        include_bytes!("../assets/fonts/IBMPlexMono-Bold.ttf"),
        include_bytes!("../assets/fonts/IBMPlexMono-Italic.ttf"),
        include_bytes!("../assets/fonts/IBMPlexMono-BoldItalic.ttf"),
        include_bytes!("../assets/fonts/Caveat-Variable.ttf"),
    ];
    cx.text_system().add_fonts(fonts.iter().map(|f|std::borrow::Cow::Borrowed(*f)).collect()).expect("load writing fonts");
}

impl Page {
    pub fn paint(&mut self,b:Bounds<Pixels>,w:&mut Window,cx:&mut App){
        let available=f32::from(b.size.width)-88.;
        let width=if self.prefs.width==0.{available}else{self.prefs.width.min(available)}.max(32.);
        let x=b.origin.x+(b.size.width-px(width))*0.5;
        let mut y=b.origin.y+b.size.height*0.18+px(0.85-self.offset);
        let (_,ink,accent)=self.prefs.colors();
        let selection=self.doc.selection();
        let spans=self.doc.spans();
        let groups=self.doc.alternatives();
        let mut span=0;
        let mut group=0;
        let base=font(self.prefs.font.clone());
        self.rows.clear();
        for block in self.doc.lines(){
            let start=block.range.start;
            let text=&self.doc.text()[block.range];
            let level=match block.kind{editor::LineKind::Heading(n)=>n,_=>0};
            let scale=match level{1=>1.5,2=>1.25,3=>1.1,0=>1.,_=>1.02};
            let fs=self.prefs.font_size*scale;
            let height=px(if level==0{(fs*1.8).round()}else{(fs*match level{1=>1.32,2=>1.38,3=>1.45,_=>1.55}).floor()});
            let mut runs:Vec<TextRun>=vec![];
            for (i,ch) in text.char_indices(){
                let at=i+start;
                let mut face=base.clone();
                let mut color:Hsla=rgb(ink).into();
                if level>0{
                    face.weight=FontWeight::BOLD;
                    color=color.blend(Hsla::from(rgb(accent)).opacity(0.18));
                }
                while spans.get(span).is_some_and(|s|s.range.end<=at){span+=1}
                while groups.get(group).is_some_and(|g|g.range.end<=at){group+=1}
                let mut underline=self.mark.as_ref().is_some_and(|r|r.contains(&at));
                if let Some(s)=spans.get(span).filter(|s|s.range.contains(&at)){
                    if s.bold{face.weight=FontWeight::BOLD}
                    if s.italic{face.style=FontStyle::Italic}
                    if s.code{face.family="IBM Plex Mono".into()}
                    if s.href.is_some(){color=rgb(accent).into()}
                    if s.ghost{color=color.opacity(0.38)}
                    underline|=s.underline||s.href.is_some();
                }
                let alt=!self.read && groups.get(group).is_some_and(|g|g.range.contains(&at));
                let selected=selection.contains(&at);
                let run=TextRun{len:ch.len_utf8(),font:face,color,
                    background_color:selected.then(||Hsla::from(rgb(accent)).opacity(0.42)),
                    underline:(underline||alt).then_some(UnderlineStyle{thickness:px(1.),color:alt.then(||rgb(accent).into()),..Default::default()}),
                    strikethrough:None};
                if let Some(last)=runs.last_mut() && last.font==run.font && last.color==run.color && last.background_color==run.background_color && last.underline==run.underline {
                    last.len+=run.len;
                }else{runs.push(run)}
            }
            if runs.is_empty(){
                runs.push(TextRun{len:1,font:font(self.prefs.font.clone()),color:rgb(ink).into(),background_color:None,underline:None,strikethrough:None});
            }
            let content=if text.is_empty(){" "}else{text};
            let lines=w.text_system().shape_text(content.to_owned().into(),px(fs),&runs,Some(px(width)),None).expect("shape paragraph");
            for line in lines{
                let origin=point(x,y);
                y+=line.size(height).height;
                if y>b.top() && origin.y<b.bottom(){
                    line.paint_background(origin,height,TextAlign::Left,None,w,cx).expect("selection");
                    line.paint(origin,height,TextAlign::Left,None,w,cx).expect("paragraph");
                    if self.caret && selection.is_empty() && (start..=start+text.len()).contains(&selection.start)
                        && let Some(p)=line.position_for_index(selection.start-start,height){
                        let caret=origin+p+point(px(0.),(height-px(fs*1.25))*0.5);
                        w.paint_quad(fill(Bounds::new(caret,size(px(2.),px(fs*1.25))),rgb(ink)));
                    }
                }
                self.rows.push(Row{start,origin,height,line});
            }
        }
        self.limit=(f32::from(y-b.origin.y-b.size.height*0.55)+self.offset).max(0.);
    }
}
